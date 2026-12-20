/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import QtQuick.Window
import org.kde.layershell as LayerShell
import "HappyBot/Bridge" as Bridge

/**
 * The window shared by the popup (ResultsPopup.qml) and the floating Happy Bot
 * (FloatingButton.qml): a frameless Wayland layer-shell surface on the top
 * layer, placed by margins from the screen's top left (`place`). `anchorPopup` and `placeResizedPopup` keep
 * one edge fixed while the content grows or shrinks; `movePopup` is a drag.
 * Positions are those of the main content's left edge: the conversation list
 * slides out on the left (`leftExtra`, its width while shown), so the window
 * grows and shrinks on its left side and the content the user is looking at
 * stays where it is (unless the screen's left edge is in the way). While
 * `keepRightEdge`, the layer-shell surface is anchored by its right edge
 * instead: a margin change takes effect at once, a new size only with the
 * next frame, so a window that grows on its left and moved its left margin
 * showed the old frame shifted left for a frame (the flicker seen when the
 * list slid out, 2026-11-30); anchored on the right, only the size changes.
 *
 * File and folder choosers (QtQuick.Dialogs) are ordinary windows, which the
 * top layer would cover. Each chooser opened from this window reports itself
 * through `chooserVisible` (its `parentWindow` is this window); while any is
 * open the window drops to the bottom layer, under the chooser, and comes
 * back on top when the last one closes. Subclasses keep the window open
 * while `openChoosers` is above zero (their `holdOpen`). It also drops while
 * this window's Settings window is open (`settingsInFront`).
 *
 * A layer change is double-buffered: the compositor applies it with the
 * surface's next commit. A resting window has nothing new to draw when a
 * chooser or Settings closes. Commit the pending layer after the binding
 * below runs, even if the renderer skips the frame.
 */
Window {
    id: window

    readonly property int screenWidth: screen?.width ?? 1280
    readonly property int screenHeight: screen?.height ?? 720
    property point screenPosition
    property point popupPosition: Qt.point(-1, -1)
    property point resizeOrigin
    property int resizeOriginHeight: 0
    property bool popupGrowsUp: false
    signal popupMoved(int x, int y)
    property bool settingsInFront: false
    property int openChoosers: 0  // file and folder choosers open over this window
    property int leftExtra: 0  // width shown left of the main content (the conversation list), in pixels
    // Anchor the surface by its right edge (Wayland), for windows whose width changes on their left: see above.
    property bool keepRightEdge: false
    onKeepRightEdgeChanged: place(screenPosition.x, screenPosition.y)  // the same place, from the other edge

    function chooserVisible(shown) {
        openChoosers = Math.max(0, openChoosers + (shown ? 1 : -1));
    }
    // Hidden with a chooser still open: start on top again next time.
    onVisibleChanged: if (!visible) openChoosers = 0

    color: "transparent"
    flags: Qt.FramelessWindowHint
    readonly property bool behind: openChoosers > 0 || settingsInFront
    readonly property Bridge.Presentation surface: Bridge.Presentation {}
    onBehindChanged: Qt.callLater(function() { window.surface.commitLayer(window); })
    LayerShell.Window.layer: behind ? LayerShell.Window.LayerBottom : LayerShell.Window.LayerTop
    LayerShell.Window.anchors: LayerShell.Window.AnchorTop
        | (keepRightEdge ? LayerShell.Window.AnchorRight : LayerShell.Window.AnchorLeft)
    // Coordinates are relative to the screen, including the space reserved by panels.
    LayerShell.Window.exclusionZone: -1

    function movePopup(position) {
        place(position.x, position.y);
        popupPosition = Qt.point(screenPosition.x + leftExtra, screenPosition.y);
        anchorPopup(popupPosition.x, popupPosition.y, height);
        popupMoved(popupPosition.x, popupPosition.y);
    }

    // Keep the original edge across the whole resize, including animated frames. `left` is where the main
    // content starts; the window itself starts `leftExtra` further left.
    function anchorPopup(left, top, openingHeight) {
        resizeOrigin = Qt.point(left, Math.max(0, Math.min(top, screenHeight - openingHeight)));
        resizeOriginHeight = openingHeight;
    }

    // `extra` and `targetWidth` are the list's width and the window's width once the change in progress has
    // finished. Callers work them out from their sources at the moment of the call: while the list opens or
    // closes, `leftExtra` and `width` can still hold the old values, and keeping the window on screen with
    // the old, wider width would push it left and leave it there.
    function placeResizedPopup(targetHeight, horizontalOffset = 0, extra = leftExtra, targetWidth = width) {
        const bottom = resizeOrigin.y + resizeOriginHeight;
        popupGrowsUp = targetHeight <= bottom;
        place(resizeOrigin.x + horizontalOffset - extra, popupGrowsUp ? bottom - height : resizeOrigin.y, targetWidth);
    }

    function place(left, top, targetWidth = width) {
        const next = Qt.point(
            Math.round(Math.max(0, Math.min(left, screenWidth - targetWidth))),
            Math.round(Math.max(0, Math.min(top, screenHeight - height))));
        LayerShell.Window.margins = keepRightEdge
            ? ({ left: 0, top: next.y, right: Math.max(0, screenWidth - next.x - targetWidth), bottom: 0 })
            : ({ left: next.x, top: next.y, right: 0, bottom: 0 });
        screenPosition = next;
        requestUpdate();
    }
}
