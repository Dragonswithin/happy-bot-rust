#!/usr/bin/env bash
# Wire parity: call every read-only GET route of the HTTP contract on the
# reference Python daemon and the Rust daemon, both started from the same
# synthetic profile, and report differences in status and JSON shape.
#
#   tests/wire/compare.sh [KDE_CHECKOUT] [PROFILE]
#
# PROFILE defaults to tests/visual/profiles/populated.json (its .data folder
# is copied in too). Both daemons run inside a private user and network
# namespace without a session bus, so neither can reach the internet, the
# user's desktop or the live daemon. /app/wait (a long poll) is skipped.
# Both health checks, every status, shapes and selected behavior must pass.
# shapes.py lists the allowed differences for the bundled visual profiles.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
profile=$(realpath "${2:-$root/tests/visual/profiles/populated.json}")
bin=$(cd "${CARGO_TARGET_DIR:-$root/target}/debug" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
source "$root/tests/visual/profile.sh"
timestamp=$(date +%s)
for side in py rust; do
    stage_comparison_profile "$profile" "$tmp/$side" "$timestamp"
done
python3 -IB - "$root/docs/PORTING-INVENTORY.md" > "$tmp/routes" <<'PY'
import re, sys
doc = open(sys.argv[1]).read().split("## HTTP contract\n")[1].split("## Command line\n")[0]
routes = set()
for row in doc.splitlines():
    if row.startswith("| ") and "| Count |" not in row:
        routes.update(re.findall(r"`(/[a-z0-9/-]+)`", row.split("|")[3]))
args = {"/conversation": "?id=visual-chat-0001", "/search": "?q=report", "/quick": "?q=2%2B2",
        "/library/search": "?q=earth", "/photos/search": "?q=beach", "/search/web": "?q=news",
        "/library/article": "?book=x&path=A/Earth", "/library/page": "?book=x&path=A/Earth",
        "/quick/app": "?id=org.kde.konsole.desktop", "/storage": "?kind=models"}
print("\n".join(r + args.get(r, "") for r in sorted(routes) if r != "/app/wait"))
PY
env -u DBUS_SESSION_BUS_ADDRESS -u WAYLAND_DISPLAY -u HAPPY_BOT_DAEMON_URL \
    unshare -r -n -- bash -c '
    set -eu
    ip link set lo up
    tmp=$1 bin=$2 kde=$3 root=$4 profile=$5
    source "$root/tests/visual/profile.sh"
    start_comparison_calendar "$root" "$tmp/dav.port" "$tmp/"{py,rust}/config/happy-bot/config.json
    (export HOME=$tmp/py/home XDG_CONFIG_HOME=$tmp/py/config XDG_DATA_HOME=$tmp/py/data XDG_RUNTIME_DIR=$tmp/py/run
     export XDG_CACHE_HOME=$tmp/py/cache XDG_STATE_HOME=$tmp/py/state
     cd "$tmp/py"; PYTHONPATH=$kde/src exec setsid python3 -m happy_bot.daemon_http --foreground --port 0) >"$tmp/py.log" 2>&1 &
    py=$!
    (export HOME=$tmp/rust/home XDG_CONFIG_HOME=$tmp/rust/config XDG_DATA_HOME=$tmp/rust/data XDG_RUNTIME_DIR=$tmp/rust/run
     export XDG_CACHE_HOME=$tmp/rust/cache XDG_STATE_HOME=$tmp/rust/state
     exec setsid "$bin/happy-bot-daemon" --foreground --port 0) >"$tmp/rust.log" 2>&1 &
    rust=$!
    # Each daemon leads its own process group; stop helpers with it.
    trap "kill -- -$py -$rust ${dav:+-$dav} 2>/dev/null || true" EXIT
    for ((i = 0; i < 200; i++)); do
        [[ -s $tmp/py/run/happy-bot/daemon.json && -s $tmp/rust/run/happy-bot/daemon.json ]] && break
        sleep 0.05
    done
    mapfile -t routes < "$tmp/routes"
    python3 -IB "$root/tests/wire/shapes.py" "$profile" \
        "$(jq -r .base_url "$tmp/py/run/happy-bot/daemon.json")" "$(cat "$tmp/py/run/happy-bot/token")" \
        "$(jq -r .base_url "$tmp/rust/run/happy-bot/daemon.json")" "$(cat "$tmp/rust/run/happy-bot/token")" \
        "${routes[@]}"
' _ "$tmp" "$bin" "$kde" "$root" "$profile"
