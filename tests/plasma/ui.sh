#!/usr/bin/env bash
# Run the Plasma UI suite (tests/plasma/ui) and the theme coverage check
# against the staged Rust package in a disposable home and private bus.
#
#   tests/plasma/ui.sh [NAME]    NAME runs only tests/plasma/ui/tst_NAME.qml
#
# Requires the debug build and desktop/build.sh. The suite imports the package
# as ../plasmoid/io.github.dragonswithin.happybot, so the staged package is
# copied there inside the temporary folder, which is removed on exit.
set -euo pipefail
umask 077
root=$(cd "$(dirname "$0")/../.." && pwd)
source "$root/tests/qt-runner.sh"
runner=$(find_qt_runner)
bin=$(cd "${CARGO_TARGET_DIR:-$root/target}/debug" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$tmp"/{tests,plasmoid,home,config,data,state,cache}
cp -R "$bin/desktop/share/plasma/plasmoids/io.github.dragonswithin.happybot.rust" "$tmp/plasmoid/io.github.dragonswithin.happybot"
python3 -IB "$root/tests/plasma/theme_coverage.py" "$tmp/plasmoid"
ui="$tmp/plasmoid/io.github.dragonswithin.happybot/contents/ui"
cp "$root/tests/plasma/ui/"{tst_*.qml,touchTargets.js} "$tmp/tests/"
# Run the sensor editing scenarios in the staged System info page.
cp "$root/tests/assistant/AssistantTestCase.qml" "$tmp/tests/"
sed 's|import "../ui" as Happy|import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as Happy|' \
    "$root/tests/assistant/tst_SensorAlerts.qml" > "$tmp/tests/tst_SensorAlerts.qml"
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_STATE_HOME="$tmp/state"
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software HAPPY_BOT_CLIENT="$bin/happy-bot"
unset DBUS_SESSION_BUS_ADDRESS WAYLAND_SOCKET SWAYSOCK HAPPY_BOT_DAEMON_URL
cd "$tmp"
"$root/tests/bus-session.sh" "$runner" -import "$ui" -input "$tmp/tests${1:+/tst_$1.qml}"
