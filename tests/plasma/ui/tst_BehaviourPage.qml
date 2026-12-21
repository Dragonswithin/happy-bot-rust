// SPDX-License-Identifier: MIT
// Checks the Behaviour settings page (SetupBehavior.qml): two layout mistakes that once made it
// unusable, and its touch-friendly number presets:
// - Its two sets of choices, "Ask before it" (approval_policy) and "The app you're in"
//   (agent.app_context), must be separate. Qt Quick radio buttons with the same parent are one
//   exclusive set unless given a ButtonGroup, so the two once acted as one in a shared form
//   and choosing one setting cleared the other.
// - The "Your instructions" box grows with long text and pushes the character count and buttons
//   down (it once grew and drew its text over them). It does not scroll inside the scrolling page,
//   where it would catch a finger's swipe (roadmap Phase 27).
// - The long number ranges have one-press presets beside them (roadmap Phase 27).
// The page is given a stand-in settings dialog (`page`) whose save only records the changed
// settings. Run with the Qt 6 runner:
//   /usr/lib/qt6/bin/qmltestrunner -input tests/tst_BehaviourPage.qml
import QtQuick
import QtQuick.Controls as QQC2
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 600
    height: 1600

    // Plasma supplies i18n in the applet's context.
    function i18n(message) { return message; }
    function i18np(single, plural, count) { return count === 1 ? single : plural; }

    HappyBot.SetupBehavior {
        id: behaviour
        page: ({
            client: { request: function() {} },
            terminals: [], suggestedInstructions: "",
            saved: [],
            save: function(change) {  // records what a change would set on a copy of the settings
                const copy = JSON.parse(JSON.stringify(this.settings));
                change(copy);
                this.saved.push(copy);
            },
            settings: { approval_policy: "danger", agent: {
                app_context: "local", local_only: false, notify_after_seconds: 60, max_steps: 20,
                command_timeout_seconds: 60, disabled_tool_groups: [], instructions: "", terminal: "" } }
        })
    }

    TestCase {
        name: "BehaviourPage"
        when: windowShown

        function radios(item, found) {
            for (const child of item.children) {
                if (child instanceof QQC2.RadioButton) found.push(child);
                radios(child, found);
            }
            return found;
        }

        function find(item, test) {
            if (test(item)) return item;
            for (const child of item.children) {
                const found = find(child, test);
                if (found) return found;
            }
            return null;
        }

        function test_longInstructionsGrowTheBoxAboveTheCount() {
            const editor = find(behaviour, item => item instanceof QQC2.TextArea);
            const count = find(behaviour, item => item instanceof QQC2.Label && item.text.indexOf("4000") >= 0);
            verify(editor && count);
            verify(!find(behaviour, item => item instanceof QQC2.ScrollView));  // no box scrolling inside the page
            const height = editor.height;
            editor.text = "A standing preference that wraps over more than one line of the box.\n".repeat(40);
            tryVerify(() => editor.height > height * 2);  // it grows with the text, so the page scrolls instead
            tryVerify(() => count.mapToItem(behaviour, 0, 0).y >= editor.mapToItem(behaviour, 0, 0).y + editor.height,
                      2000, "the character count is below the box");
        }

        // A long range has common values one press away, beside its number box (roadmap Phase 27).
        function test_presetsSetALongRangeInOnePress() {
            const presets = find(behaviour, item => item.objectName === "commandTimePresets");
            verify(!!presets && presets.visible);
            const five = find(presets, item => item.text === "5 minutes" && typeof item.clicked === "function");
            verify(!!five);
            mouseClick(five);
            compare(behaviour.page.saved[behaviour.page.saved.length - 1].agent.command_timeout_seconds, 300);
        }

        function test_eachSettingKeepsItsOwnChoice() {
            const buttons = radios(behaviour, []);
            compare(buttons.length, 6);   // three approval choices, then three app-context choices
            const checked = () => buttons.map(button => button.checked);
            compare(checked(), [true, false, false, true, false, false]);
            buttons[4].toggle();          // "Any AI may see it"
            compare(checked(), [true, false, false, false, true, false]);
            buttons[1].toggle();          // "Changes anything at all"
            compare(checked(), [false, true, false, false, true, false]);
        }
    }
}
