/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import QtQuick.Templates as T
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3

/**
 * A scrolling page of Happy Bot's window (ResultsView.qml's pages, ConversationDrawer.qml, FileResults.qml):
 * Plasma's ScrollView with PopupDragArea.qml under its content, so dragging empty space with a mouse moves a
 * floating window while a finger's swipe there scrolls the page (roadmap Phase 27). `popup` is the view.
 *
 * Once the vertical scroll bar has shown, its room stays kept (`scrollBarRoom`) until the page is hidden.
 * Plasma's ScrollView gives the bar its room only while it shows, so a page whose height follows its width
 * (System info's square cards, Home's grid) could otherwise flip without end: the bar narrows the page, the
 * narrower page fits, the bar hides, the page widens and overflows again. That froze the window (the
 * maintainer, 2026-12-02; tests/tst_ScrollBarRoom.qml). Keeping the room means the page narrows at most once.
 */
PlasmaComponents3.ScrollView {
    id: scroll
    required property var popup

    // Whether the page's width leaves the vertical bar its room: while the bar shows, and after that until the
    // page is hidden. ResultsView.qml's `homeChrome` reads it so Home's window width matches.
    // Set (never bound), one event-loop turn after the bar shows, so the padding below does not feed back into
    // the bar's own size while Qt is still working it out.
    property bool scrollBarRoom: false
    readonly property bool barShown: T.ScrollBar.vertical?.visible ?? false
    function keepRoom() { if (barShown && visible) scrollBarRoom = true; }
    onBarShownChanged: if (barShown) Qt.callLater(keepRoom)
    Component.onCompleted: Qt.callLater(keepRoom)
    onVisibleChanged: if (!visible) scrollBarRoom = false

    readonly property real scrollBarWidth: scrollBarRoom && !Kirigami.Settings.isMobile
        ? T.ScrollBar.vertical.implicitWidth : 0
    leftPadding: mirrored ? scrollBarWidth : 0
    rightPadding: mirrored ? 0 : scrollBarWidth

    // Put the drag area inside the viewport so controls and scrollbars receive
    // presses first, and ScrollView's own background cannot intercept them.
    property PopupDragArea dragArea: PopupDragArea {
        popup: scroll.popup
        parent: scroll.contentItem?.contentItem ?? null
        z: -1
        x: scroll.contentItem?.contentX ?? 0
        y: scroll.contentItem?.contentY ?? 0
        width: scroll.contentItem?.width ?? 0
        height: scroll.contentItem?.height ?? 0
    }
}
