// SPDX-License-Identifier: MIT
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 500
    function i18n(text, value) { return text.replace("%1", value ?? ""); }
    function i18np(one, many, count) { return (count === 1 ? one : many).replace("%1", count); }

    HappyBot.ConfigKeyboardShortcuts { id: shortcuts; anchors.fill: parent; cfg_daemonUrl: "http://127.0.0.1:9" }

    TestCase {
        name: "RewriteShortcut"
        when: windowShown
        function test_open_and_rewrite_share_the_keyboard_shortcuts_page() {
            const preferences = HappyBot.SharedUiPreferences;
            const original = preferences.saved;
            try {
                verify(findChild(shortcuts, "readyShortcuts").visible);
                const button = findChild(shortcuts, "rewriteShortcut");
                verify(!!button);
                const plate = button.children.find(item => item instanceof HappyBot.PopupControlBackground);
                preferences.saved = {robot_mascot: true, robot_style: "orbit", floating_opacity: 40, popup_width: 30, popup_height: 26};
                verify(button.visible && button.enabled);
                compare(plate.accent, HappyBot.Look.robotDesign("orbit").accent);
                verify(!plate.nativeLook);
                preferences.saved = Object.assign({}, preferences.saved, {robot_mascot: false});
                verify(plate.nativeLook);
                compare(button.Accessible.name, "Change the Rewrite selected text shortcut");
                button.forceActiveFocus();
                verify(button.activeFocus);
            } finally {
                preferences.saved = original;
            }
        }
    }
}
