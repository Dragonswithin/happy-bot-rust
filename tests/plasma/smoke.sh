#!/usr/bin/env bash
# Exercise the existing widget's actual token reader and HTTP client on a private bus.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp/home" "$tmp/qml"
cp "$root/tests/plasma/tst_Reads.qml" "$kde/plasmoid/io.github.dragonswithin.happybot/contents/ui/DaemonClient.qml" "$tmp/qml"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_STATE_HOME="$tmp/state"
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
    QT_QPA_PLATFORM=offscreen /usr/lib/qt6/bin/qmltestrunner -input "$2/qml"
' _ "$root" "$tmp"
