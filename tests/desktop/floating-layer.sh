#!/usr/bin/env bash
# Verify the layer-shell button with virtual KWin on a private bus.
# Usage: tests/desktop/floating-layer.sh [BUILD_DIR]
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
build=$(cd "${1:-${CARGO_TARGET_DIR:-$root/target}/debug}" && pwd)
for tool in kwin_wayland kscreen-doctor dbus-run-session python3; do
    command -v "$tool" >/dev/null || { echo "SKIP: $tool is not installed"; exit 0; }
done
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp"/{home,config/happy-bot,data,cache,state}
export HOME=$tmp/home XDG_CONFIG_HOME=$tmp/config XDG_DATA_HOME=$tmp/data
export XDG_CACHE_HOME=$tmp/cache XDG_STATE_HOME=$tmp/state XDG_CURRENT_DESKTOP=KDE
export XDG_SESSION_TYPE=wayland QT_QPA_PLATFORM=wayland LC_ALL=C.UTF-8
export HAPPY_BOT_CLIENT=$build/happy-bot PATH="$build:$PATH"
unset HAPPY_BOT_DAEMON_URL HAPPY_BOT_PORTABLE WAYLAND_SOCKET SWAYSOCK
for mascot in true false; do
    printf '{"ui":{"robot_style":"rivet","robot_mascot":%s,"mascot_animations":false,"first_run_skipped":true,"floating_docked":true}}\n' \
        "$mascot" > "$XDG_CONFIG_HOME/happy-bot/config.json"
    echo "robot_mascot=$mascot"
    cd "$tmp"
    if ! "$root/tests/bus-session.sh" python3 -IB "$root/tests/desktop/floating-layer.py" "$build" 2>session.log; then
        # Desktop portals log their own errors after the failed check.
        grep -aE '^[A-Za-z.]*(Error|Exception)' session.log || tail -30 session.log
        for file in kwin.log daemon.log ui.log; do
            if [[ -s $file ]]; then tail -10 "$file"; fi
        done
        exit 1
    fi
done
