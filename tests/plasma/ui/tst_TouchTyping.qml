// SPDX-License-Identifier: MIT
// Less typing and fewer hidden saves, for the on-screen keyboard (roadmap Phase 27, step 5): a long drop-down
// (AssistantComboBox.qml, more than 15 options) opens with a "Find…" field that scrolls to the first option
// containing the text, a short one has none, and both are a fingertip tall; a pair's typed value
// (PairsEditor.qml) is saved by its Save button as well as by leaving the field.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 500
    height: 700
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    HappyBot.AssistantComboBox {
        id: voices
        width: 300
        model: Array.from({length: 60}, (_, n) => "Voice " + String(n).padStart(2, "0") + (n === 47 ? " (Ruby)" : ""))
    }
    HappyBot.AssistantComboBox {
        id: sizes
        y: 60
        width: 300
        model: ["Small", "Medium", "Large"]
    }
    HappyBot.PairsEditor {
        id: pairs
        y: 140
        width: 480
        pairs: ({TOKEN: null})
    }
    SignalSpy { id: edits; target: pairs; signalName: "edited" }

    TestCase {
        name: "TouchTyping"
        when: windowShown

        function test_a_long_list_can_be_searched_and_a_short_one_not() {
            verify(voices.findable && !sizes.findable);
            verify(voices.height >= HappyBot.Look.touchTarget - 1 && sizes.height >= HappyBot.Look.touchTarget - 1);
            voices.popup.open();
            tryVerify(() => voices.popup.opened);
            const find = findChild(voices.popup.contentItem, "comboFind");
            verify(!!find && find.visible);
            find.text = "ruby";
            const list = voices.popup.contentItem;
            tryVerify(() => list.indexAt(list.width / 2, list.contentY + list.height / 2) >= 40);  // scrolled to it
            find.forceActiveFocus();
            keyClick(Qt.Key_Return);
            tryCompare(voices, "currentIndex", 47);
            verify(!voices.popup.visible);
            sizes.popup.open();
            tryVerify(() => sizes.popup.opened);
            verify(!sizes.popup.contentItem.headerItem);
            sizes.popup.close();
        }

        function test_a_pair_is_saved_by_its_button() {
            let value = null;
            const visit = item => {
                if (item.placeholderText === "Stored; type to replace") value = item;
                for (const child of item.children) visit(child);
            };
            visit(pairs);
            verify(!!value);
            const save = findChild(pairs, "pairSave");
            verify(!save.visible);
            value.text = "new-secret";
            tryVerify(() => save.visible && save.width > 0);
            mouseClick(save);
            compare(edits.count, 1);
            compare(edits.signalArguments[0][0].TOKEN, "new-secret");
        }
    }
}
