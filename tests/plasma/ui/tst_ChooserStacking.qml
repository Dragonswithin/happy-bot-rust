// SPDX-License-Identifier: MIT
// Happy Bot's own windows (PositionedWindow.qml) sit on the top layer. A file or folder chooser is an
// ordinary window, so while one is open the window must drop below it and stay open, then come back
// on top; hiding the window forgets choosers left open. tests/test_chooser_stacking.py checks that
// every chooser in the widget reports itself.
import QtQuick
import QtQuick.Dialogs as Dialogs
import QtTest
import org.kde.layershell as LayerShell
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    HappyBot.PositionedWindow {
        id: win
        width: 200
        height: 200
        visible: true
        // Declared inside an item, as every chooser in the widget is.
        Item {
            id: holder
            Dialogs.FolderDialog {
                id: chooser
                parentWindow: holder.Window.window
                onVisibleChanged: parentWindow?.chooserVisible?.(visible)
            }
        }
    }

    TestCase {
        name: "ChooserStacking"
        when: windowShown

        function test_a_real_chooser_moves_the_window_below_it_while_open() {
            compare(chooser.parentWindow, win);
            chooser.open();
            tryCompare(win, "openChoosers", 1);
            compare(win.LayerShell.Window.layer, LayerShell.Window.LayerBottom);
            chooser.close();
            tryCompare(win, "openChoosers", 0);
            compare(win.LayerShell.Window.layer, LayerShell.Window.LayerTop);
        }

        function test_window_steps_below_open_choosers() {
            compare(win.LayerShell.Window.layer, LayerShell.Window.LayerTop);
            win.chooserVisible(true);
            win.chooserVisible(true);
            compare(win.openChoosers, 2);
            compare(win.LayerShell.Window.layer, LayerShell.Window.LayerBottom);
            win.chooserVisible(false);
            compare(win.LayerShell.Window.layer, LayerShell.Window.LayerBottom);  // one still open
            win.chooserVisible(false);
            win.chooserVisible(false);  // an extra close never goes below zero
            compare(win.openChoosers, 0);
            compare(win.LayerShell.Window.layer, LayerShell.Window.LayerTop);
            win.chooserVisible(true);
            win.visible = false;
            compare(win.openChoosers, 0);
            win.visible = true;
            compare(win.LayerShell.Window.layer, LayerShell.Window.LayerTop);
        }
    }
}
