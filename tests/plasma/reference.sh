#!/usr/bin/env bash
# Exercise upstream UI tests against the staged Rust package in a disposable home.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
source "$root/tests/qt-runner.sh"
runner=$(find_qt_runner)
bin=$(cd "${CARGO_TARGET_DIR:-$root/target}/debug" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp"/{tests,plasmoid,home,config,data,state,cache}
cp -R "$bin/desktop/share/plasma/plasmoids/io.github.dragonswithin.happybot.rust" "$tmp/plasmoid/io.github.dragonswithin.happybot"
ui="$tmp/plasmoid/io.github.dragonswithin.happybot/contents/ui"
cp "$kde/tests/"{tst_*.qml,touchTargets.js} "$tmp/tests/"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_STATE_HOME="$tmp/state"
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software HAPPY_BOT_CLIENT="$bin/happy-bot"
unset DBUS_SESSION_BUS_ADDRESS WAYLAND_SOCKET SWAYSOCK HAPPY_BOT_DAEMON_URL
cd "$tmp"
"$kde/scripts/test_session.sh" "$runner" -import "$ui" -input "$tmp/tests${2:+/tst_$2.qml}"
