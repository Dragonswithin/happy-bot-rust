// SPDX-License-Identifier: MIT
// The TestCase of the assistant suite's tst_*.qml files that click. It adds
// clicks that wait for the layout. smoke.sh copies it next to those files.
//
// A page that opens, grows or gets another width moves its controls only in the
// window's next frame, which a busy computer draws late. mouseClick() aims at the
// control's place at that moment, so before that frame it can miss the control.
import QtQuick
import QtTest

TestCase {
    /** Wait until everything in the window of `control` is in its place. */
    function settle(control) {
        verify(waitForPolish(control.Window.window), "The window is still being laid out: " + control.objectName);
    }

    /** Click the middle of `control` once the window is laid out. */
    function clickWhenSettled(control) {
        settle(control);
        mouseClick(control);
    }
}
