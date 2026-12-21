// SPDX-License-Identifier: MIT
// SkynetSection.qml, Skynet mode on the Advanced page: the switch alone never turns it on; it reveals a warning
// with "Turn on Skynet mode" and "Cancel", and only the first saves `skynet_mode`. Turning it off saves at once.
// The section and its revealed controls follow a non-default mascot and Native, including a switch of theme while
// the warning is open, and still work afterwards. The settings store is a fake that keeps what is saved.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 680
    height: 700
    function i18n(text) { return text }

    QtObject {
        id: store
        property var settings: ({skynet_mode: false, approval_policy: "danger", ui: {robot_mascot: true, robot_style: "sprig"}})
        property int saves: 0
        function save(change, done) {
            const copy = JSON.parse(JSON.stringify(settings));
            change(copy);
            settings = copy;
            saves += 1;
            if (done) done();
        }
    }

    HappyBot.SkynetSection {
        id: section
        width: parent.width
        page: store
    }

    TestCase {
        name: "SkynetSection"
        when: windowShown

        function init() {
            store.settings = {skynet_mode: false, approval_policy: "danger", ui: {robot_mascot: true, robot_style: "sprig"}};
            store.saves = 0;
            section.confirming = false;
        }

        function test_the_switch_asks_before_turning_it_on() {
            const toggle = findChild(section, "skynetSwitch");
            const confirm = findChild(section, "skynetConfirm");
            verify(findChild(section, "skynetSettingsEmblem"));
            verify(!toggle.checked);
            mouseClick(toggle);
            tryCompare(confirm, "visible", true);
            compare(store.saves, 0, "the switch alone saves nothing");
            mouseClick(findChild(section, "skynetConfirmCancel"));
            tryCompare(confirm, "visible", false);
            verify(!toggle.checked);
            compare(store.settings.skynet_mode, false);

            mouseClick(toggle);
            tryCompare(confirm, "visible", true);
            mouseClick(findChild(section, "skynetConfirmOn"));
            compare(store.settings.skynet_mode, true);
            compare(store.settings.approval_policy, "danger", "the approval choice is kept for later");
            verify(!confirm.visible);
            verify(toggle.checked);

            mouseClick(toggle);
            compare(store.settings.skynet_mode, false, "turning it off needs no confirmation");
            verify(!toggle.checked);
        }

        function test_follows_the_theme_with_the_warning_open() {
            const toggle = findChild(section, "skynetSwitch");
            compare(section.nativeLook, false);
            mouseClick(toggle);
            const confirm = findChild(section, "skynetConfirm");
            tryCompare(confirm, "visible", true);
            store.settings = Object.assign({}, store.settings, {ui: {robot_mascot: false}});
            tryCompare(section, "nativeLook", true);
            verify(confirm.visible, "switching theme keeps the warning open");
            mouseClick(findChild(section, "skynetConfirmOn"));
            compare(store.settings.skynet_mode, true, "still works after the theme changed");
        }
    }
}
