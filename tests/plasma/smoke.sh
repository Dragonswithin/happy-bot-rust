#!/usr/bin/env bash
# Exercise the Plasma client and floating shortcut against an isolated Rust daemon.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp/home" "$tmp/qml" "$tmp/config/happy-bot"
cp "$root/tests/plasma"/tst_*.qml "$tmp/qml/"
cp -R "$kde/plasmoid/io.github.dragonswithin.happybot/contents" "$tmp/"
printf '%s\n' '{"ui":{"floating_docked":true,"floating_x":24,"floating_y":100,"robot_style":"rivet"}}' > "$tmp/config/happy-bot/config.json"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_STATE_HOME="$tmp/state"
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software
env -u DBUS_SESSION_BUS_ADDRESS "$kde/scripts/test_session.sh" bash -eu -o pipefail -c '
    "$1/target/debug/happy-bot-daemon" --foreground --port 0 &
    daemon=$!
    trap "kill -TERM $daemon; wait $daemon" EXIT
    for ((i=0; i<100; i++)); do
        test -s "$XDG_RUNTIME_DIR/happy-bot/daemon.json" && break
        sleep 0.05
    done
    url=$( "$1/target/debug/happy-bot" status | jq -er .base_url )
    echo "singleton SessionAddress 1.0 SessionAddress.qml" > "$2/qml/qmldir"
    echo "pragma Singleton
import QtQml
QtObject { readonly property string url: \"$url\" }" > "$2/qml/SessionAddress.qml"
    /usr/lib/qt6/bin/qmltestrunner -input "$2/qml"
' _ "$root" "$tmp"
