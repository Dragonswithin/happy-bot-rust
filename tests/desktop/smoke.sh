#!/usr/bin/env bash
# Run against staged files only. The sibling checkout supplies an isolated bus.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
kde=$(cd "${1:-$root/../happy-bot-kde}" && pwd)
bin=$(cd "${CARGO_TARGET_DIR:-$root/target}/debug" && pwd)
source "$root/tests/qt-runner.sh"
runner=$(find_qt_runner)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp"/{home/Documents/Finance,config/happy-bot,cache,data/applications,state,bin,qml}
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data"
export XDG_CACHE_HOME="$tmp/cache" XDG_STATE_HOME="$tmp/state" XDG_DATA_DIRS=/usr/share
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software
export HAPPY_BOT_CLIENT="$bin/happy-bot" PATH="$tmp/bin:$bin:$PATH"
unset HAPPY_BOT_DAEMON_URL HAPPY_BOT_PLOCATE_DB DBUS_SESSION_BUS_ADDRESS WAYLAND_SOCKET SWAYSOCK
cp "$root/tests/desktop"/tst_*.qml "$tmp/qml/"
package="$bin/desktop/share/plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents"
cp -R "$package/portable" "$tmp/ui"
cp -R "$package/images" "$tmp/"
cp "$bin/desktop/share/applications/"*.desktop "$tmp/data/applications/"
cp "$root/tests/desktop/"{run.sh,wayland.py,compositor.py} "$tmp/"
cd "$tmp"
"$kde/scripts/test_session.sh" bash run.sh "$runner" "${2:-offscreen}"
