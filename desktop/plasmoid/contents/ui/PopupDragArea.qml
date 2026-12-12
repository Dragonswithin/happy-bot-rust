/*
    SPDX-License-Identifier: MIT
*/

import QtQuick

/**
 * Moves Happy Bot's window by dragging an empty part of it, in the floating and positioned windows
 * (`popup.windowPosition` set; ResultsView.qml's `previewWindowMove`, `windowMoved`, `endWindowMove`).
 * A drag starts past the desktop's drag distance, so a click still reaches what is under it.
 *
 * One layout for mouse and touch (roadmap Phase 27): under a page (PopupScrollView.qml) a finger must scroll,
 * so a press a touch screen made (`source` synthesized from touch) is let through to the scroll area unless
 * `anyPointer` is set; the title row's area sets it, so every pointer can move the window there. A mouse or
 * touchpad moves the window from either.
 */
MouseArea {
    required property var popup
    property bool anyPointer: false  // also a finger (the title row); otherwise mouse and touchpad only

    enabled: popup?.windowPosition != null
    cursorShape: dragging ? Qt.ClosedHandCursor : Qt.ArrowCursor
    preventStealing: true
    scrollGestureEnabled: false

    property point pressPosition
    property point pressOrigin
    property bool dragging: false

    onPressed: mouse => {
        if (!anyPointer && mouse.source !== Qt.MouseEventNotSynthesized) {
            mouse.accepted = false;  // a finger: let the page scroll
            return;
        }
        pressPosition = mapToItem(null, mouse.x, mouse.y);
        pressOrigin = popup.windowPosition();
        dragging = false;
    }
    onPositionChanged: mouse => {
        const point = mapToItem(null, mouse.x, mouse.y);
        const dx = point.x - pressPosition.x;
        const dy = point.y - pressPosition.y;
        if (!dragging && Math.abs(dx) + Math.abs(dy) < Qt.styleHints.startDragDistance)
            return;
        dragging = true;
        popup.previewWindowMove(Qt.point(pressOrigin.x + dx, pressOrigin.y + dy));
    }
    onReleased: mouse => {
        if (dragging) {
            const point = mapToItem(null, mouse.x, mouse.y);
            popup.windowMoved(Qt.point(pressOrigin.x + point.x - pressPosition.x,
                                       pressOrigin.y + point.y - pressPosition.y));
            popup.endWindowMove();
        }
        dragging = false;
    }
    onCanceled: {
        if (dragging)
            popup.endWindowMove();
        dragging = false;
    }
}
