#!/usr/bin/env bash
# Exercise the Plasma client and floating shortcut against an isolated Rust daemon.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
source "$root/tests/qt-runner.sh"
runner=$(find_qt_runner)
bin=$(cd "${CARGO_TARGET_DIR:-$root/target}/debug" && pwd)
unset HAPPY_BOT_DAEMON_URL
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp/home" "$tmp/qml" "$tmp/config/happy-bot"
cp "$root/tests/plasma"/tst_*.qml "$tmp/qml/"
cp -R "$kde/plasmoid/io.github.dragonswithin.happybot/contents" "$tmp/"
cp -R "$bin/desktop/share/plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents" "$tmp/rust"
for file in "$tmp/rust/images/happy-bot.svg" "$tmp/rust/images/"{actions,robots}/*.svg; do
    cmp "$file" "$tmp/contents/${file#"$tmp/rust/"}"
done
printf '%s\n' '{"ui":{"floating_docked":true,"floating_x":24,"floating_y":100,"robot_style":"rivet"}}' > "$tmp/config/happy-bot/config.json"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_STATE_HOME="$tmp/state"
# Exercise the checkout's client, never an installed happy-bot found on PATH.
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software HAPPY_BOT_CLIENT="$bin/happy-bot"
env -u DBUS_SESSION_BUS_ADDRESS "$kde/scripts/test_session.sh" bash -eu -o pipefail -c '
    "$1/happy-bot-daemon" --foreground --port 0 &
    daemon=$!
    trap "kill -TERM $daemon; wait $daemon" EXIT
    for ((i=0; i<100; i++)); do
        test -s "$XDG_RUNTIME_DIR/happy-bot/daemon.json" && break
        sleep 0.05
    done
    url=$( "$1/happy-bot" status | jq -er .base_url )
    echo "singleton SessionAddress 1.0 SessionAddress.qml" > "$2/qml/qmldir"
    echo "pragma Singleton
import QtQml
QtObject { readonly property string url: \"$url\" }" > "$2/qml/SessionAddress.qml"
    "$3" -import "$2/rust/ui" -input "$2/qml"
' _ "$bin" "$tmp" "$runner"
