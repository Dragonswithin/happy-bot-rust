// SPDX-License-Identifier: MIT
import QtQuick
import QtQuick.Window
import "HappyBot/Bridge" as Bridge

/**
 * The floating Happy Bot's window on Windows (stage-portable.py swaps it in
 * for ui/PositionedWindow.qml, whose header explains the placement rules).
 *
 * Same functions, other means: Plasma anchors a layer-shell surface, here the
 * window moves itself. It stays above ordinary windows, is left out of the
 * taskbar and Alt+Tab, and while `takesKeyboard` is false a click leaves the
 * user's application active. Positions are relative to the primary screen, where the
 * window stays. `screen` is no guide: it changes as soon as a window that grows
 * near an edge lies mostly on the next display.
 */
Window {
    id: window

    readonly property var home: Application.screens[0]  // Qt lists the primary one first
    readonly property int screenWidth: home?.width ?? 1280
    readonly property int screenHeight: home?.height ?? 720
    onHomeChanged: place(screenPosition.x, screenPosition.y)
    property point screenPosition
    property point popupPosition: Qt.point(-1, -1)
    property point resizeOrigin
    property int resizeOriginHeight: 0
    property bool popupGrowsUp: false
    signal popupMoved(int x, int y)
    property bool settingsInFront: false
    property int openChoosers: 0  // file and folder choosers open over this window
    property int leftExtra: 0  // width shown left of the main content (the conversation list), in pixels
    property bool keepRightEdge: false  // Plasma only: Windows moves and resizes a window in one step
    property bool takesKeyboard: true

    function chooserVisible(shown) {
        openChoosers = Math.max(0, openChoosers + (shown ? 1 : -1));
    }
    onVisibleChanged: if (!visible) openChoosers = 0

    color: "transparent"
    readonly property bool behind: openChoosers > 0 || settingsInFront
    readonly property Bridge.Presentation surface: Bridge.Presentation {}
    flags: Qt.Tool | Qt.FramelessWindowHint | Qt.NoDropShadowWindowHint
        | (behind ? 0 : Qt.WindowStaysOnTopHint) | (takesKeyboard ? 0 : Qt.WindowDoesNotAcceptFocus)

    function movePopup(position) {
        place(position.x, position.y);
        popupPosition = Qt.point(screenPosition.x + leftExtra, screenPosition.y);
        anchorPopup(popupPosition.x, popupPosition.y, height);
        popupMoved(popupPosition.x, popupPosition.y);
    }

    function anchorPopup(left, top, openingHeight) {
        resizeOrigin = Qt.point(left, Math.max(0, Math.min(top, screenHeight - openingHeight)));
        resizeOriginHeight = openingHeight;
    }

    function placeResizedPopup(targetHeight, horizontalOffset = 0, extra = leftExtra, targetWidth = width) {
        const bottom = resizeOrigin.y + resizeOriginHeight;
        popupGrowsUp = targetHeight <= bottom;
        place(resizeOrigin.x + horizontalOffset - extra, popupGrowsUp ? bottom - height : resizeOrigin.y, targetWidth);
    }

    function place(left, top, targetWidth = width) {
        screenPosition = Qt.point(
            Math.round(Math.max(0, Math.min(left, screenWidth - targetWidth))),
            Math.round(Math.max(0, Math.min(top, screenHeight - height))));
        x = (home?.virtualX ?? 0) + screenPosition.x;
        y = (home?.virtualY ?? 0) + screenPosition.y;
    }
}
