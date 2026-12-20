/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Window

import org.kde.plasma.core as PlasmaCore
import org.kde.layershell as LayerShell

/**
 * The assistant's popup window: it opens next to the panel icon or bar
 * and holds ResultsView.qml, including the field the user types into. This
 * file owns only window behaviour; what is shown is in ResultsView.qml.
 *
 * The panel icon, shortcut and inline search bar all open the same focused
 * composer. The dialog starts anchored to its panel and closes on focus loss.
 *
 * `location` is the panel's edge; the field goes on the side facing the
 * panel. `hiddenAt` records when the window last hid, so main.qml can tell
 * that a click on the icon was the click that just closed it. The view's
 * signals are re-emitted unchanged; `dismissed` is emitted whenever it hides.
 */
PositionedWindow {
    id: popup

    required property AssistantSession session
    readonly property alias page: resultsView
    property alias fingerInput: resultsView.fingerInput
    property real hiddenAt: 0
    property Item anchorItem
    property bool toolOpened: false
    property int location: PlasmaCore.Types.Floating
    popupPosition: Qt.point(session.ui.panel_popup_x ?? -1, session.ui.panel_popup_y ?? -1)
    screen: anchorItem?.Window.window?.screen ?? null

    function layoutPopup() {
        if (!visible || resultsView.windowMoveInProgress)
            return;
        if (resultsView.fullSizeTool)
            toolOpened = true;
        else if (!toolOpened && (!session.hasTranscript || session.chatParked))
            anchorOnOpen();
        if (resizeOriginHeight > 0) {
            // The list's width and the final window width, from their sources (see PositionedWindow.qml).
            const extra = resultsView.sidebarShownWidth;
            placeResizedPopup(height, 0, extra, Math.min(resultsView.mainWidth + extra, screen?.width ?? Infinity));
        }
    }

    function anchorOnOpen() {
        if (!screen || !anchorItem?.Window.window)
            return;
        if (popupPosition.x >= 0 && popupPosition.y >= 0) {
            anchorPopup(popupPosition.x, popupPosition.y, height);  // saved where the content starts
            return;
        }
        // Where the content (not the window) starts: the conversation list always extends to its left,
        // so opening or closing the list never moves the chat, on the start screen or in a chat.
        const contentWidth = Math.min(resultsView.mainWidth, screen.width);
        const topLeft = anchorItem.mapToGlobal(0, 0);
        let left = topLeft.x - resultsView.Screen.virtualX;
        let top = topLeft.y - resultsView.Screen.virtualY;
        const panel = anchorItem.Window.window;
        if (location === PlasmaCore.Types.LeftEdge)
            left = panel.width;
        else if (location === PlasmaCore.Types.RightEdge)
            left = screen.width - panel.width - contentWidth;
        else if (location === PlasmaCore.Types.TopEdge)
            top = panel.height;
        else if (location === PlasmaCore.Types.BottomEdge)
            top = screen.height - panel.height - height;
        else
            top += anchorItem.height;
        anchorPopup(left, top, height);
    }

    // The conversation list grows the window on its left, so the chat itself stays put.
    leftExtra: resultsView.sidebarShownWidth
    keepRightEdge: true  // only the list changes its width, on the left (PositionedWindow.qml)
    onLeftExtraChanged: layoutPopup()
    onPopupMoved: (x, y) => session.saveUi({ panel_popup_x: x, panel_popup_y: y })
    // Placed in the same step as the resize, so the new size and position reach the compositor together
    // and the content never sits in the wrong place under the pointer for a frame.
    onWidthChanged: layoutPopup()
    onHeightChanged: layoutPopup()
    onScreenChanged: Qt.callLater(layoutPopup)

    signal closeRequested()
    signal dismissed()

    width: Math.min(resultsView.implicitWidth, screen?.width ?? resultsView.implicitWidth)
    height: Math.min(resultsView.implicitHeight, screen?.height ?? resultsView.implicitHeight)
    title: Messages.i18n("Happy Bot")
    settingsInFront: resultsView.settingsVisible
    LayerShell.Window.scope: "happy-bot-panel-popup"
    LayerShell.Window.keyboardInteractivity: LayerShell.Window.KeyboardInteractivityOnDemand

    // Pinned windows, ongoing Help captures and open file or folder choosers keep it open when focus moves.
    readonly property bool holdOpen: session.capturing || resultsView.settingsVisible || resultsView.windowPinned || openChoosers > 0
    onActiveChanged: {
        if (!active && visible && !holdOpen)
            Qt.callLater(dismissIfInactive);
    }

    function dismissIfInactive() {
        if (!active && visible && !holdOpen)
            visible = false;
    }

    /** Takes the keyboard back after another window was briefly made active. */
    function refocus() {
        if (visible) {
            requestActivate();
            resultsView.focusInput();
        }
    }

    onVisibleChanged: {
        if (visible) {
            toolOpened = false;
            anchorOnOpen();
            layoutPopup();
            Qt.callLater(refocus);
        } else {
            popup.hiddenAt = Date.now();
            popup.dismissed();
        }
    }

    AssistantPage {
        id: resultsView
        clientName: "panel"
        anchors.fill: parent
        session: popup.session
        shown: popup.visible
        onRevealRequested: {
            if (popup.visible) Qt.callLater(popup.refocus)
            else popup.visible = true
        }
        fieldAtBottom: popup.location === PlasmaCore.Types.BottomEdge
        windowPosition: () => popup.screenPosition
        onWindowMoved: position => popup.movePopup(position)
        onActivatedResult: if (!windowPinned) popup.closeRequested()
        onCloseRequested: popup.closeRequested()
    }
}
