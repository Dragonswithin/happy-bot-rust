// SPDX-License-Identifier: MIT
// HappyBotMenu.qml, Happy Bot's right-click menu: the widget's own actions run when chosen, Tasks is reported,
// and the last entry is "Remove from panel" on the panel and "Quit Happy Bot" on the floating Happy Bot.
// Plain objects stand in for the widget's actions; nothing outside the test runs.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 400
    height: 400
    function i18n(text) { return text; }

    component FakeAction: QtObject {
        property string text
        property var icon: ({name: "configure"})
        property bool visible: true
        property int triggered: 0
        function trigger() { triggered += 1; }
    }
    FakeAction { id: configure; text: "Configure Happy Bot…" }
    FakeAction { id: wizard; text: "Setup wizard…" }
    FakeAction { id: newChat; text: "New conversation" }
    FakeAction { id: feedback; text: "Send feedback…"; visible: false }

    HappyBot.HappyBotMenu {
        id: panelMenu
        configureAction: configure
        wizardAction: wizard
        newChatAction: newChat
        feedbackAction: feedback
    }
    HappyBot.HappyBotMenu {
        id: appMenu
        standalone: true
        configureAction: configure
        wizardAction: wizard
        newChatAction: newChat
        feedbackAction: feedback
    }

    SignalSpy { id: tasks; target: panelMenu; signalName: "tasksRequested" }
    SignalSpy { id: removes; target: panelMenu; signalName: "removeRequested" }
    SignalSpy { id: quits; target: appMenu; signalName: "quitRequested" }

    TestCase {
        name: "HappyBotMenu"
        when: windowShown

        // Items of a closed menu all report hidden: read them with it open.
        function shown(menu) {
            menu.open();
            tryCompare(menu, "opened", true);
            const texts = [];
            for (let i = 0; i < menu.count; ++i) {
                const item = menu.itemAt(i);
                if (item.visible && item.text !== undefined) texts.push(item.text);
            }
            menu.close();
            return texts;
        }

        function entry(menu, text) {
            for (let i = 0; i < menu.count; ++i)
                if (menu.itemAt(i).text === text) return menu.itemAt(i);
            return null;
        }

        function test_entries_on_the_panel_and_the_floating_app() {
            compare(shown(panelMenu), ["Configure Happy Bot…", "Setup wizard…", "Tasks", "New conversation",
                                       "Remove from panel"]);
            compare(shown(appMenu), ["Configure Happy Bot…", "Setup wizard…", "Tasks", "New conversation",
                                     "Quit Happy Bot"]);
        }

        function test_choosing_entries() {
            entry(panelMenu, "Configure Happy Bot…").triggered();
            entry(panelMenu, "New conversation").triggered();
            compare(configure.triggered, 1);
            compare(newChat.triggered, 1);
            entry(panelMenu, "Tasks").triggered();
            compare(tasks.count, 1);
            entry(panelMenu, "Remove from panel").triggered();
            compare(removes.count, 1);
            entry(appMenu, "Quit Happy Bot").triggered();
            compare(quits.count, 1);
        }
    }
}
