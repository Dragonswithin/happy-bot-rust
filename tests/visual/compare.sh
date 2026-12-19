#!/usr/bin/env bash
# Visual parity: draw the same assistant pages with the original and the
# rewrite, from identical synthetic profiles, and compare them pixel by pixel.
#
#   tests/visual/compare.sh [KDE_CHECKOUT] [OUT_DIR]
#   PROFILE=tests/visual/profiles/populated.json tests/visual/compare.sh ...
#
# Side "kde" runs the reference package's QML with its own client against
# the reference Python daemon (PYTHONPATH=KDE_CHECKOUT/src). Side "rust" runs
# the staged Rust package against the Rust daemon. Each side gets a private
# HOME, XDG directories and session bus (the reference test_session.sh), and
# a copy of the same config.json: PROFILE, by default profiles/empty.json. Pages are drawn offscreen with the software
# renderer at a fixed size, inside a private user and network namespace. compare.py reports the share of changed pixels
# per page and writes overlays to OUT_DIR/diff. OUT_DIR defaults to a new
# folder under /var/tmp, outside the repository, and is kept for review.
#
# Requires the debug build and desktop/build.sh, Python 3 with Pillow, and
# the Plasma 5 support QML module used by the reference client.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
out=${2:-$(mktemp -d /var/tmp/happy-bot-visual.XXXXXXXX)}
source "$root/tests/qt-runner.sh"
runner=$(find_qt_runner)
bin=$(cd "${CARGO_TARGET_DIR:-$root/target}/debug" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$out"/{kde,rust}
profile=${PROFILE:-$root/tests/visual/profiles/empty.json}
cp "$profile" "$tmp/config.json"
side() {
    local name=$1 ui=$2 images=$3 start=$4
    local home="$tmp/$name"
    mkdir -p "$home"/{home,config/happy-bot,data,cache,state,qml}
    cp "$tmp/config.json" "$home/config/happy-bot/config.json"
    # A profile may bring data: PROFILE.data/ is copied into the data folder,
    # with @NOW@ replaced by the current time so retention keeps it.
    if [[ -d "${profile%.json}.data" ]]; then
        mkdir -p "$home/data/happy-bot"
        cp -R "${profile%.json}.data/." "$home/data/happy-bot/"
        find "$home/data/happy-bot" -type f -name '*.json' -exec sed -i "s/@NOW@/$(date +%s)/g" {} +
        chmod -R go-rwx "$home/data/happy-bot"
    fi
    cp -R "$ui" "$home/ui"
    cp -R "$images" "$home/images"
    cp "$root/tests/visual/tst_Snapshot.qml" "$home/qml/"
    (
        cd "$home"
        export HOME="$home/home" XDG_CONFIG_HOME="$home/config" XDG_DATA_HOME="$home/data"
        export XDG_CACHE_HOME="$home/cache" XDG_STATE_HOME="$home/state" XDG_DATA_DIRS=/usr/share
        export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software LANG=C.UTF-8 TZ=UTC
        export HAPPY_BOT_CLIENT="$bin/happy-bot"
        unset HAPPY_BOT_DAEMON_URL WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK DBUS_SESSION_BUS_ADDRESS
        # A private user and network namespace: loopback is the fixture's own,
        # so the reference client's fixed fallback port cannot reach a live
        # session daemon. Both daemons listen there on the same port.
        unshare -r -n -- bash -c 'ip link set lo up && exec "$@"' _ \
        "$kde/scripts/test_session.sh" bash -eu -o pipefail -c '
            # Its own process group, so helpers it starts (the reference
            # daemon runs udevadm monitor) stop with it.
            setsid bash -c "$1" & daemon=$!
            trap "kill -- -$daemon 2>/dev/null; wait $daemon 2>/dev/null || true" EXIT
            for ((i=0;i<200;i++)); do [[ -s "$XDG_RUNTIME_DIR/happy-bot/daemon.json" ]] && break; sleep 0.05; done
            url=$(jq -er .base_url "$XDG_RUNTIME_DIR/happy-bot/daemon.json")
            printf "singleton Snapshot 1.0 Snapshot.qml\n" > qml/qmldir
            conversation=$(basename "$(ls "$HOME/../data/happy-bot/conversations/"*.json 2>/dev/null | head -1)" .json)
            printf "pragma Singleton\nimport QtQml\nQtObject { readonly property string url: \"%s\"; readonly property string out: \"%s\"; readonly property string conversation: \"%s\" }\n" "$url" "$2" "$conversation" > qml/Snapshot.qml
            "$3" -import "$PWD/ui" -input "$PWD/qml"
        ' _ "$start" "$out/$name" "$runner"
    )
}
package="$bin/desktop/share/plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents"
side kde "$kde/plasmoid/io.github.dragonswithin.happybot/contents/ui" \
    "$kde/plasmoid/io.github.dragonswithin.happybot/contents/images" \
    "PYTHONPATH=$(printf %q "$kde/src") python3 -m happy_bot.daemon_http --foreground --port 19000"
side rust "$package/ui" "$package/images" "$(printf %q "$bin/happy-bot-daemon") --foreground --port 19000"
echo "Snapshots and overlays: $out"
python3 -IB "$root/tests/visual/compare.py" "$out"
