// SPDX-License-Identifier: MIT
// Happy Bot's windows (PositionedWindow.qml) keep the main content still when the conversation list
// slides out on the left (`leftExtra`): the window grows and shrinks on its left side, positions are
// those of the content's left edge, and only the screen's left edge can push the window right.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    HappyBot.PositionedWindow {
        id: win
        width: 300
        height: 200
        visible: true
    }

    TestCase {
        name: "WindowPlacement"
        when: windowShown

        function cleanup() {
            win.leftExtra = 0;
            win.width = 300;
        }

        function test_opening_and_closing_the_list_keeps_the_content_still() {
            verify(win.screenWidth >= 800);
            win.anchorPopup(400, 100, 200);
            win.placeResizedPopup(200);
            compare(win.screenPosition.x, 400);
            // The list opens: the window is wider and starts further left; the content still starts at 400.
            win.width = 450;
            win.leftExtra = 150;
            win.placeResizedPopup(200);
            compare(win.screenPosition.x, 250);
            compare(win.screenPosition.x + win.leftExtra, 400);
            // The list closes: back where it was, not pulled left.
            win.width = 300;
            win.leftExtra = 0;
            win.placeResizedPopup(200);
            compare(win.screenPosition.x, 400);
        }

        function test_only_the_screen_edge_pushes_the_window_right() {
            win.anchorPopup(50, 100, 200);
            win.width = 450;
            win.leftExtra = 150;
            win.placeResizedPopup(200);
            compare(win.screenPosition.x, 0);
        }

        function test_a_moved_window_remembers_where_its_content_starts() {
            win.width = 450;
            win.leftExtra = 150;
            win.movePopup(Qt.point(200, 120));
            compare(win.popupPosition.x, 350);
            win.width = 300;
            win.leftExtra = 0;
            win.placeResizedPopup(200);
            compare(win.screenPosition.x, 350);
        }
    }
}
