// SPDX-License-Identifier: MIT
// What a finger reaches without a right button or hover (roadmap Phase 27, one mode for mouse and touch): a
// press held on the panel icon or the panel bar's logo opens Happy Bot's menu (a right-click still does, and a
// held press is not also a click), and says it was a finger's, for main.qml to show the menu inside the popup
// (a popup window cannot open from a touch); every saved row in the conversation list shows Pin and Delete, and Delete
// asks in the row ("Delete" or "Keep") before deleting; with a paired phone the open chat's row shows its code. Touch is simulated with TestCase.touchEvent; the
// daemon is a fake that records what was asked.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 600
    height: 600
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    HappyBot.CompactRepresentation { id: compact; width: 40; height: 40 }
    SignalSpy { id: compactMenus; target: compact; signalName: "menuRequested" }
    SignalSpy { id: compactClicks; target: compact; signalName: "clicked" }

    HappyBot.PanelBar { id: bar; y: 60; width: 300; height: 36 }
    SignalSpy { id: barMenus; target: bar; signalName: "menuRequested" }
    SignalSpy { id: barClicks; target: bar; signalName: "iconClicked" }

    QtObject {
        id: daemon
        property bool busy: false
        property string conversationId: "c1"
        property string pictureSession: ""
        property var chatDrafts: ({})
        property bool phonePaired: false
        property var carryAnswer: ({ok: true, qr: ["101", "010", "111"]})
        function carryToPhone(id, done) { done(carryAnswer); }
        property var deleted: []
        property var pinned: []
        function deleteConversation(id) { deleted = deleted.concat([id]); }
        function pinConversation(id, on) { pinned = pinned.concat([[id, on]]); }
        function showPictures(id) {}
    }
    Item {  // the drawer runs its parent's whole height, as in the window
        y: 120
        width: 360
        height: 400
        HappyBot.ConversationDrawer {
            id: drawer
            width: 360
            session: daemon
            popup: null
            chats: [{id: "c1", title: "Open chat", updated: 2}, {id: "c2", title: "Older chat", updated: 1}]
        }
    }

    TestCase {
        name: "PressAndHold"
        when: windowShown

        // A finger held still past the press-and-hold time, then lifted.
        function hold(item, x, y) {
            const touch = touchEvent(item);
            touch.press(0, item, x, y).commit();
            wait(Qt.styleHints.mousePressAndHoldInterval + 200);
            touch.release(0, item, x, y).commit();
            wait(50);
        }

        function test_the_panel_icon_menu_by_holding() {
            hold(compact, 20, 20);
            compare([compactMenus.count, compactClicks.count], [1, 0]);
            verify(compact.pressedByFinger);  // main.qml shows this menu inside the popup
            mouseClick(compact, 20, 20, Qt.RightButton);
            compare(compactMenus.count, 2);
            mouseClick(compact, 20, 20);
            compare(compactClicks.count, 1);
        }

        function test_the_panel_bar_menu_by_holding_the_logo() {
            const logo = findChild(bar, "panelLogo");
            tryVerify(() => logo.width > 0);
            hold(logo, logo.width / 2, logo.height / 2);
            compare([barMenus.count, barClicks.count], [1, 0]);
            verify(bar.menuByFinger);  // main.qml shows this menu inside the popup
            mouseClick(bar, bar.width / 2, bar.height / 2, Qt.RightButton);
            compare(barMenus.count, 2);
            verify(!bar.menuByFinger);  // a right-click's menu is its own popup window
            mouseClick(logo);
            compare(barClicks.count, 1);
        }

        function row(id) { return findChild(drawer, "conversation-" + id); }
        function inRow(id, name) { return findChild(row(id), name); }

        function test_every_row_shows_pin_and_delete_and_delete_asks() {
            tryVerify(() => row("c2") && row("c2").width > 0);
            for (const id of ["c1", "c2"])  // no hover needed, the open chat or not
                verify(inRow(id, "conversationDelete").visible, id);
            mouseClick(inRow("c2", "conversationDelete"));
            verify(inRow("c2", "conversationDeleteYes").visible && !inRow("c2", "conversationDelete").visible);
            waitForRendering(drawer);
            mouseClick(inRow("c2", "conversationDeleteNo"));  // Keep
            compare(daemon.deleted, []);
            verify(inRow("c2", "conversationDelete").visible);
            mouseClick(inRow("c2", "conversationDelete"));
            waitForRendering(drawer);  // the row lays out its two answers before one is pressed
            mouseClick(inRow("c2", "conversationDeleteYes"));
            compare(daemon.deleted, ["c2"]);
        }

        function test_the_open_chat_shows_a_code_for_a_paired_phone() {
            tryVerify(() => row("c1") && row("c1").width > 0);
            verify(!inRow("c1", "conversationCarry").visible);
            daemon.phonePaired = true;
            tryVerify(() => inRow("c1", "conversationCarry").visible);
            verify(!inRow("c2", "conversationCarry").visible, "only the open chat");
            waitForRendering(drawer);
            mouseClick(inRow("c1", "conversationCarry"));
            tryVerify(() => inRow("c1", "conversationCarryCode").visible);
            verify(inRow("c1", "conversationCarryCode").width >= 30);
            mouseClick(inRow("c1", "conversationCarry"));
            verify(!inRow("c1", "conversationCarryText").visible);
            daemon.carryAnswer = {error: "Pair a phone first."};
            waitForRendering(drawer);
            mouseClick(inRow("c1", "conversationCarry"));
            tryVerify(() => inRow("c1", "conversationCarryText").text === "Pair a phone first.");
            verify(!inRow("c1", "conversationCarryCode").visible);
            daemon.phonePaired = false;
        }
    }
}
