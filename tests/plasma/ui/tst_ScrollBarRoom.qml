// SPDX-License-Identifier: MIT
// A page whose height follows its width (System info's square cards, SystemInfoView.qml) must not make its
// scroll bar flip on and off without end (PopupScrollView.qml, `scrollBarRoom`): the bar narrows the page, the
// narrower page fits, the bar hides, the page widens and overflows again. That loop froze Happy Bot's window on
// System info (the maintainer, 2026-12-02). Once the bar has shown, its room stays kept until the page is hidden,
// so the page narrows at most once. The page here is one square as wide as the viewport, in a scroll view a few
// pixels shorter than that square.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 400
    height: 400

    QtObject {
        id: popup
        function windowPosition() { return Qt.point(0, 0); }
        function previewWindowMove(point) {}
        function windowMoved(point) {}
        function endWindowMove() {}
    }

    HappyBot.PopupScrollView {
        id: scroll
        popup: popup
        width: 300
        height: 290
        contentItem: Flickable {
            id: flick
            contentWidth: width
            contentHeight: square.height
            Rectangle { id: square; width: flick.width; height: width; color: "gray" }
        }
    }

    property int widthChanges: 0
    Connections {
        target: flick
        function onWidthChanged() { widthChanges += 1; }
    }

    TestCase {
        name: "ScrollBarRoom"
        when: windowShown

        function test_the_page_narrows_once_and_keeps_the_room() {
            tryVerify(() => scroll.scrollBarRoom);
            verify(scroll.scrollBarWidth > 4, "the style's scroll bar takes room");
            tryCompare(flick, "width", scroll.width - scroll.scrollBarWidth);
            const settled = widthChanges;
            wait(500);  // many event-loop rounds: a flipping bar would change the width each one
            compare(widthChanges, settled);
            compare(flick.width, scroll.width - scroll.scrollBarWidth);
            verify(scroll.scrollBarRoom);
        }

        function test_the_room_is_given_back_when_the_page_closes() {
            tryVerify(() => scroll.scrollBarRoom);
            scroll.visible = false;
            verify(!scroll.scrollBarRoom);
            compare(scroll.scrollBarWidth, 0);
            scroll.visible = true;
        }
    }
}
