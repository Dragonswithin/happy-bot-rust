// SPDX-License-Identifier: MIT
// Scrolling wins over moving (roadmap Phase 27, one mode for mouse and touch): in a floating window, a finger's
// swipe on an empty part of a page (PopupScrollView.qml) scrolls it, while the same drag with a mouse moves the
// window (PopupDragArea.qml), and the title row moves it for a finger too (`anyPointer`). The window is a fake
// `popup` that counts the moves it is asked for.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 400
    height: 400

    QtObject {
        id: popup
        property int previews: 0
        property int moved: 0
        function windowPosition() { return Qt.point(100, 100); }
        function previewWindowMove(point) { previews += 1; }
        function windowMoved(point) { moved += 1; }
        function endWindowMove() {}
    }

    HappyBot.PopupScrollView {
        id: scroll
        popup: popup
        width: 300
        height: 300
        Flickable {
            id: flick
            acceptedButtons: Qt.NoButton  // as every page: a mouse scrolls with the wheel and moves the window
            contentWidth: width
            contentHeight: 2000
            Item { width: 300; height: 2000 }  // empty: nothing but the page under the finger
        }
    }

    HappyBot.PopupDragArea {  // as ResultsView.qml's title row
        id: titleRow
        popup: popup
        anyPointer: true
        y: 320
        width: 300
        height: 40
    }

    TestCase {
        name: "TouchScroll"
        when: windowShown

        function init() {
            flick.contentY = 0;
            popup.previews = 0;
            popup.moved = 0;
        }

        function test_a_finger_scrolls_the_page() {
            const touch = touchEvent(scroll);
            touch.press(0, scroll, 150, 250).commit();
            for (let y = 240; y >= 60; y -= 20)
                touch.move(0, scroll, 150, y).commit();
            touch.release(0, scroll, 150, 60).commit();
            tryVerify(() => flick.contentY > 50);
            compare([popup.previews, popup.moved], [0, 0]);
        }

        function test_a_finger_moves_the_window_by_the_title_row() {
            const touch = touchEvent(titleRow);
            touch.press(0, titleRow, 20, 20).commit();
            for (let x = 40; x <= 200; x += 20)
                touch.move(0, titleRow, x, 20).commit();
            touch.release(0, titleRow, 200, 20).commit();
            verify(popup.previews > 0);
            compare(popup.moved, 1);
        }

        function test_a_mouse_moves_the_window() {
            mousePress(scroll, 150, 250);
            for (let y = 240; y >= 60; y -= 20)
                mouseMove(scroll, 150, y, -1, Qt.LeftButton);
            mouseRelease(scroll, 150, 60);
            verify(popup.previews > 0);
            compare(popup.moved, 1);
            compare(flick.contentY, 0);
        }
    }
}
