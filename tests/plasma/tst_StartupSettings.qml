// Check that starting at login lives on the Behaviour page's Startup section, not on
// Appearance, and that its checkbox drives the isolated daemon's login entry.
import QtQuick
import QtTest
import "../rust/ui" as Rewrite

Item {
    id: fixture
    width: 900
    height: 700

    function i18n(message) { return message; }
    function i18np(single, plural, count) { return count === 1 ? single : plural; }
    function i18nc(context, message) { return message; }

    Rewrite.DaemonClient { id: client; configuredUrl: SessionAddress.url }

    Loader { id: behaviour; anchors.fill: parent; active: false; source: "../rust/ui/ConfigBehavior.qml" }
    Loader { id: appearance; anchors.fill: parent; active: false; source: "../rust/ui/ConfigAppearance.qml" }

    TestCase {
        name: "RustStartupSettings"
        when: windowShown

        property var reply

        function find(item, name) {
            if (!item)
                return null;
            if (item.objectName === name || item.text === name)
                return item;
            for (const child of item.children || []) {
                const found = find(child, name);
                if (found)
                    return found;
            }
            return null;
        }

        function autostart() {
            reply = null;
            client.request("GET", "/app", null, data => reply = data, problem => reply = problem);
            tryVerify(() => reply !== null);
            return reply.autostart;
        }

        function cleanup() {
            behaviour.active = false;
            appearance.active = false;
        }

        function test_appearance_has_no_login_switch() {
            appearance.active = true;
            tryCompare(appearance, "status", Loader.Ready);
            wait(100);
            verify(find(appearance.item, "Dock to screen edge") !== null);
            compare(find(appearance.item, "Start Happy Bot at login"), null);
        }

        function test_behaviour_startup_section_toggles_the_login_entry() {
            compare(autostart(), false);
            behaviour.active = true;
            tryCompare(behaviour, "status", Loader.Ready);
            let box = null;
            tryVerify(() => (box = find(behaviour.item, "startAtLogin")) !== null);
            compare(box.text, "Start Happy Bot at login");
            verify(box.visible);
            verify(box.enabled);
            compare(box.checked, false);
            box.toggle();
            box.toggled();
            tryVerify(() => autostart() === true);
            tryCompare(box, "checked", true);
            box.toggle();
            box.toggled();
            tryVerify(() => autostart() === false);
            tryCompare(box, "checked", false);
        }
    }
}
