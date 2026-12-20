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
# Use the original coverage check on both UI trees, including the Qt-only controls.
cp "$kde/tests/test_theme_coverage.py" "$tmp/tests/"
python3 -IB -m unittest discover -s "$tmp/tests" -p test_theme_coverage.py
ui="$tmp/plasmoid/io.github.dragonswithin.happybot/contents/ui"
cp "$kde/tests/"{tst_*.qml,touchTargets.js} "$tmp/tests/"
# The KDE sensor editor lived in Notifications. Test the link left in its
# place, and run the sensor editing scenarios in the staged System info page.
sed 's|import "../ui" as Happy|import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as Happy|' \
    "$root/tests/assistant/tst_SensorAlerts.qml" > "$tmp/tests/tst_SensorAlerts.qml"
# The upstream wizard mock leaves two voice writes outstanding. The Rust
# client serializes saves. Acknowledge each in the temporary copy, checking
# that the second choice waits and keeping both upstream value assertions.
python3 -IB - "$tmp/tests/tst_WebStartIntegration.qml" <<'PY'
from pathlib import Path
import sys

wizard = Path(sys.argv[1])
content = wizard.read_text()
# The mock also delivers live theme updates to an already-completed GET.
# Give each subsequent update a fresh request. A page must ignore stale reads.
marker = 'function latest(path) {'
assert content.count(marker) == 1
content = content.replace('latest("/settings").success(', 'settingsRead().success(')
content = content.replace(marker, '''function settingsRead() {
            let request = latest("/settings");
            if (request.answered) {
                findChild(view, "settingsMessage").parent.reload();
                request = latest("/settings");
            }
            compare(request.method, "GET");
            verify(!request.answered);
            request.answered = true;
            return request;
        }
        ''' + marker)
for line, previous in [
    ('const useLessac = findChild(view, "useVoice-en_US-lessac-medium");',
     'const firstVoice = latest("/settings");'),
    ('const picked = latest("/settings");',
     'verify(latest("/settings") === firstVoice);\n            firstVoice.success(firstVoice.body);'),
    # The next scenario starts with no voice configured.
    ('findChild(view, "voiceLanguage").activated(0);',
     'picked.success(picked.body);\n            settingsRead().success({settings});'),
]:
    if content.count(line) != 1:
        raise SystemExit("Check the reference wizard fixture for changes to voice selection")
    content = content.replace(line, previous + "\n            " + line)
wizard.write_text(content)

notifications = wizard.with_name("tst_Notifications.qml")
content = notifications.read_text()
start = content.index('function test_sensor_editor()')
end = content.index('function test_independent_choices_and_master()', start)
assert 'findChild(page, "configureSensors")' in content[start:end]
notifications.write_text(content[:start] + '''function test_sensor_link() {
            let opened = false;
            page.openSystemInfo = () => { opened = true; };
            const link = findChild(page, "openSystemInfo");
            tryVerify(() => link.visible);
            verify(!findChild(page, "configureSensors"));
            link.clicked();
            verify(opened);
        }
        ''' + content[end:])
PY
export HOME="$tmp/home" XDG_CONFIG_HOME="$tmp/config" XDG_DATA_HOME="$tmp/data" XDG_CACHE_HOME="$tmp/cache" XDG_STATE_HOME="$tmp/state"
export QT_QPA_PLATFORM=offscreen QT_QUICK_BACKEND=software HAPPY_BOT_CLIENT="$bin/happy-bot"
unset DBUS_SESSION_BUS_ADDRESS WAYLAND_SOCKET SWAYSOCK HAPPY_BOT_DAEMON_URL
cd "$tmp"
"$kde/scripts/test_session.sh" "$runner" -import "$ui" -input "$tmp/tests${2:+/tst_$2.qml}"
