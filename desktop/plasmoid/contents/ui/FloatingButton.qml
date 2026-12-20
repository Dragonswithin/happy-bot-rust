/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Window

import org.kde.kirigami as Kirigami
import org.kde.layershell as LayerShell

/**
 * The floating Happy Bot: a small round button above other windows,
 * anywhere on the screen, that opens into Happy Bot itself right where it
 * is. main.qml creates it when Happy Bot runs as its own app; it needs
 * neither the panel icon nor the panel bar.
 *
 * In edge-docked mode it rests as a narrow tab on an edge of the screen
 * (`dockEdge`): the nearer side, or the top or bottom when the button sits
 * within `edgeZone` of that edge and nearer to it than to a side (`edgeFor`),
 * so a shortcut saved away from the top and bottom keeps docking on a side.
 * On the top or bottom the tab lies along the edge and the shortcut slides
 * down or up out of it. Hover reveals the shortcut and dragging it chooses its
 * new edge. The tab is drawn thin (`tabWidth`) but answers a fingertip-sized
 * area at the edge (`tabReach` by `tabLength`, Look.qml `touchTarget`), so a
 * tap opens Happy Bot and a press held there opens the menu, with no hover
 * (roadmap Phase 27).
 *
 * It is a layer-shell surface (LayerShellQt, the protocol Plasma's own
 * panels use) on the "top" layer: above ordinary windows, below full-screen
 * ones. Closed, it never takes keyboard focus, so the application the user
 * is in stays active and can be named when the button is clicked. Its
 * position is its distance from the screen's top left (`posX`, `posY`,
 * logical pixels), applied as layer-shell margins; margins take effect only
 * with a new frame, so every move and resize also redraws.
 *
 * Closed: a click emits `clicked` (main.qml then calls `open`); dragging
 * more than a few pixels moves it, kept on the screen, and emits
 * `moved(x, y)` on release so main.qml can save the place; a right click,
 * or a press held still (for a finger), emits `menuRequested`. It is drawn at `idleOpacity`, fully under the
 * pointer, with a ring turning while `busy`.
 *
 * Open (`expanded`): the window grows from the button toward the middle of
 * the screen and holds ResultsView.qml, the same view as the panel popup:
 * the "Ask or search anything" field on the side nearest the button, then
 * file matches or the conversation. It takes keyboard focus while open
 * (layer-shell "on demand") and closes when the user clicks elsewhere, or
 * through the view's close button or Escape (`closeRequested`, which
 * main.qml answers with `close`). The view's signals are re-emitted
 * unchanged, like ResultsPopup.qml's, so main.qml treats either the same;
 * `dismissed` is emitted whenever it closes.
 *
 * When a display disconnects, the compositor closes its layer-shell
 * surfaces and Qt hides the window. Show the same window again on a
 * remaining or returning screen, keeping the shortcut's saved position.
 */
PositionedWindow {
    id: floating

    required property AssistantSession session
    property int posX: -1
    property int posY: -1
    property real idleOpacity: 0.4
    required property IconActivity activity
    property bool busy: false
    property bool useRobotMascot: false
    readonly property color shortcutAccent: Look.assistantAccent(useRobotMascot, session.ui.robot_style ?? "pip", Kirigami.Theme.highlightColor)
    property int selectedIndex: -1
    property int widthInGridUnits: 30
    property int heightInGridUnits: 26
    property bool expanded: false
    property bool toolOpened: false
    property bool menuOpen: false
    property bool menuByFinger: false  // the last `menuRequested` came from a held finger, not a right-click
    readonly property alias page: view
    readonly property alias inputText: view.inputText

    readonly property real shortcutScale: (session.ui.floating_size ?? 100) / 100
    readonly property int size: Math.round((Kirigami.Units.iconSizes.large + Kirigami.Units.largeSpacing) * shortcutScale)
    // -1 means "never placed": near the bottom right, clear of a bottom panel.
    readonly property int placedX: clampX(posX < 0 ? screenWidth - size - Kirigami.Units.gridUnit * 2 : posX)
    readonly property int placedY: clampY(posY < 0 ? screenHeight - size - Kirigami.Units.gridUnit * 5 : posY)
    // Open, the window grows away from the screen edge the button is near.
    readonly property bool growLeft: placedX + size / 2 > screenWidth / 2
    readonly property bool growUp: placedY + size / 2 > screenHeight / 2
    readonly property bool docked: session.ui.floating_docked === true
    readonly property int edgeZone: Kirigami.Units.gridUnit * 2  // how near the top or bottom docks there
    readonly property string dockEdge: edgeFor(placedX, placedY)
    readonly property bool horizontalDock: docked && (dockEdge === "top" || dockEdge === "bottom")
    readonly property int shortcutX: docked && !horizontalDock ? (dockEdge === "right" ? screenWidth - size : 0) : placedX
    readonly property int shortcutY: horizontalDock ? (dockEdge === "bottom" ? screenHeight - size : 0) : placedY
    readonly property int tabWidth: Math.min(size, 8)
    readonly property int tabHeight: Math.min(48, Math.round(size * 2 / 3))
    // The surface a resting tab leaves on the screen: wide and long enough for a finger, still small enough
    // that the application under it keeps nearly all its edge.
    readonly property int tabReach: Math.max(tabWidth, Math.min(size, Look.touchTarget))
    readonly property int tabLength: Math.max(tabHeight, Look.touchTarget)
    property bool dockHovered: false
    property real dockSlide: !docked || dockHovered || mouse.pressed || menuOpen || expanded ? 1 : 0
    Behavior on dockSlide {
        enabled: floating.docked && !floating.expanded && Kirigami.Units.longDuration > 1
        NumberAnimation { duration: Math.max(140, Kirigami.Units.shortDuration); easing.type: Easing.OutCubic }
    }
    // Grow the input surface once on entry, then slide the face within it. At rest
    // the native surface is only the tab, so nearby application controls receive clicks.
    readonly property bool tabOnly: docked && dockSlide === 0 && !dockHovered && !expanded
    readonly property int closedWidth: tabOnly ? (horizontalDock ? tabLength : tabReach) : size
    readonly property int closedHeight: tabOnly ? (horizontalDock ? tabReach : tabLength) : size

    // 0 closed, 1 open; animated, so the field slides out of the button.
    property real reveal: expanded ? 1 : 0
    Behavior on reveal {
        NumberAnimation { duration: Kirigami.Units.shortDuration; easing.type: Easing.OutCubic }
    }
    // Open, the window is exactly the view's size.
    readonly property int openWidth: Math.min(screenWidth, Math.max(1, view.width))
    readonly property int openHeight: Math.min(screenHeight, Math.max(1, view.height))

    signal clicked()
    signal menuRequested()
    signal moved(int x, int y)
    signal queryEdited(string text)
    signal accepted(string text)
    signal askRequested(string text)
    signal talkRequested()
    signal selectionMove(int delta)
    signal completeRequested()
    signal hitActivated(string location)
    signal resultActivated(var hit)
    signal fileActionRequested(var hit, string action)
    signal closeRequested()
    signal settingsRequested()
    signal dismissed()

    function clampX(value) {
        return Math.max(0, Math.min(screenWidth - size, value));
    }

    function clampY(value) {
        return Math.max(0, Math.min(screenHeight - size, value));
    }

    /** The edge a docked button at `x`, `y` rests on: "top" or "bottom" when it is within `edgeZone` of that
     *  edge and nearer to it than to a side, else "left" or "right", whichever is nearer. The zone is a fixed
     *  distance, not the button's size, so a large shortcut saved below the top keeps its side. */
    function edgeFor(x, y) {
        const left = x, right = screenWidth - size - x, top = y, bottom = screenHeight - size - y;
        const vertical = Math.min(top, bottom);
        if (vertical < Math.min(left, right) && vertical <= edgeZone)
            return top <= bottom ? "top" : "bottom";
        return left <= right ? "left" : "right";
    }

    /** Where the window goes for its current size: the button's corner stays put. */
    function layout() {
        if (mouse.dragging || view.windowMoveInProgress) {
            return;
        }
        if (expanded) {
            // The list's width and the final window width, from their sources (see PositionedWindow.qml).
            // The same formula as `width` below, from the sources: exact part way through opening, and once
            // open (where `reveal` can rest a hair under 1) the full width, list included.
            const extra = view.sidebarShownWidth;
            const fullWidth = Math.min(screenWidth, view.mainWidth + extra);
            const target = Math.round(closedWidth + (fullWidth - closedWidth) * reveal);
            placeResizedPopup(openHeight, growLeft ? fullWidth - target : 0, extra, target);
            return;
        }
        if (horizontalDock) {
            // Along the top or bottom edge, centred on the button.
            place(shortcutX + Math.round((size - closedWidth) / 2), dockEdge === "bottom" ? screenHeight - height : 0);
            return;
        }
        const top = shortcutY + Math.round((size - closedHeight) / 2);
        place(growLeft ? shortcutX + size - width : shortcutX, growUp ? top + closedHeight - height : top);
    }

    function anchorOnOpen() {
        // Where the content (not the window) starts: beside the button, with the conversation list always
        // extending to its left, whether the list is open now or opens later.
        const contentWidth = Math.min(screenWidth, view.mainWidth);
        const left = growLeft ? shortcutX + size - contentWidth : shortcutX;
        const top = growUp ? shortcutY + size - openHeight : shortcutY;
        anchorPopup(popupPosition.x >= 0 ? popupPosition.x : left,
                    popupPosition.y >= 0 ? popupPosition.y : top, openHeight);
    }

    function open() {
        if (expanded)
            return;
        toolOpened = view.fullSizeTool;
        anchorOnOpen();
        floating.expanded = true;
        layout();
        // Ask for keyboard focus once the "may take the keyboard" change has reached the compositor.
        Qt.callLater(function() {
            floating.requestActivate();
            view.focusInput();
        });
    }

    /** Takes the keyboard back after another window was briefly made active (a screenshot for "Help with …"). */
    function refocus() {
        if (floating.expanded) {
            floating.requestActivate();
            view.focusInput();
        }
    }

    function close() {
        if (floating.expanded) {
            floating.expanded = false;
            layout();
            view.popupHidden();
            floating.dismissed();
        }
    }

    function setInput(text) {
        view.setInput(text);
    }

    function resumeChat(id) {
        view.resumeChat(id);
    }

    function prepareOpen() {
        view.prepareOpen(Date.now());
    }

    function closingPopup() {
        view.closingPopup();
    }

    function parkChat() {
        view.parkChat();
    }

    function clearInput() {
        view.clearInput();
    }

    function openSetup(step = "") {
        view.openSetup(step);
    }

    width: Math.round(closedWidth + (openWidth - closedWidth) * reveal)
    height: Math.round(closedHeight + (openHeight - closedHeight) * reveal)
    // main.qml hides plasmawindowed's host window. With it as the implicit
    // transient parent, Qt defers showing the shortcut until the host reappears.
    transientParent: null
    visible: true
    title: Messages.i18n("Happy Bot")

    settingsInFront: view.settingsVisible
    LayerShell.Window.scope: "happy-bot-button"
    LayerShell.Window.keyboardInteractivity: expanded ? LayerShell.Window.KeyboardInteractivityOnDemand
                                                      : LayerShell.Window.KeyboardInteractivityNone

    Component.onCompleted: layout()
    onSizeChanged: layout()

    // Qt supplies a zero-sized placeholder when the last display disconnects.
    // Start the delay only once Qt has a usable screen for the new surface.
    Timer {
        interval: 250
        running: !floating.visible && floating.screen?.width > 0 && floating.screen?.height > 0
        onTriggered: {
            floating.visible = true;
            floating.layout();
        }
    }
    onWidthChanged: layout()
    // Home's width follows the columns its cards use (ResultsView.qml `mainWidth`); opened towards the left
    // from the button, the window keeps its edge by the button when that changes, as it does when it opens.
    property int lastMainWidth: view.mainWidth
    Connections {
        target: view
        function onMainWidthChanged() {
            const change = view.mainWidth - floating.lastMainWidth;
            floating.lastMainWidth = view.mainWidth;
            // Only beside the button: a window the user dragged somewhere keeps its left edge there.
            if (!floating.expanded || !floating.growLeft || floating.popupPosition.x >= 0 || change === 0)
                return;
            floating.resizeOrigin = Qt.point(floating.resizeOrigin.x - change, floating.resizeOrigin.y);
            floating.layout();
        }
    }
    // The conversation list grows the window on its left, so the chat itself stays put.
    leftExtra: expanded ? view.sidebarShownWidth : 0
    // Its right edge stays put while it opens towards the left and once open (the list only grows it on the
    // left), so anchor it there and the list sliding out does not flicker (PositionedWindow.qml).
    keepRightEdge: expanded && (growLeft || reveal >= 1)
    onLeftExtraChanged: layout()
    onHeightChanged: layout()
    onOpenHeightChanged: {
        if (!expanded)
            return;
        layout();
        // Which edge stays put is decided once the change is complete: a page opening can change the height
        // (Home's input box band reappearing) before `fullSizeTool` has caught up, and anchoring on that
        // in-between height grew the window from the wrong edge.
        Qt.callLater(floating.settleOpenHeight);
    }
    function settleOpenHeight() {
        if (!expanded)
            return;
        if (view.fullSizeTool)
            toolOpened = true;
        else if (!toolOpened && (!session.hasTranscript || session.chatParked))
            anchorOnOpen();
        layout();
    }
    onShortcutXChanged: layout()
    onGrowLeftChanged: layout()
    onGrowUpChanged: layout()
    onPlacedYChanged: layout()
    onShortcutYChanged: layout()
    onDockEdgeChanged: layout()
    // A click anywhere else takes focus away: close, as the panel popup does; not while `holdOpen`
    // (the application is briefly made active for a "Help with …" screenshot).
    readonly property bool holdOpen: session.capturing || view.settingsVisible || view.windowPinned || openChoosers > 0
    onActiveChanged: if (!active && expanded && !holdOpen) close()

    Timer {
        id: tuckDelay
        interval: 260
        onTriggered: if (!mouse.containsMouse && !mouse.pressed) floating.dockHovered = false
    }

    // --- open: Happy Bot itself ------------------------------------------------
    Item {
        anchors.fill: parent
        visible: floating.reveal > 0
        opacity: floating.reveal
        clip: true

        AssistantPage {
            id: view

            // Pinned to the button's corner, so it slides out of the button.
            x: floating.growLeft && floating.reveal < 1 ? parent.width - width : 0
            y: (floating.expanded ? floating.popupGrowsUp : floating.growUp) ? parent.height - height : 0
            session: floating.session
            width: Math.min(implicitWidth, floating.screenWidth)
            height: Math.min(implicitHeight, floating.screenHeight)
            useRobotMascot: floating.useRobotMascot
            fieldAtBottom: floating.growUp
            shown: floating.expanded && floating.visible
            onRevealRequested: floating.open()
            onActivatedResult: if (!windowPinned) floating.close()
            widthInGridUnits: floating.widthInGridUnits
            heightInGridUnits: floating.heightInGridUnits

            windowPosition: () => floating.screenPosition
            onWindowMoved: position => floating.movePopup(position)

            onQueryEdited: text => floating.queryEdited(text)
            onAccepted: text => floating.accepted(text)
            onAskRequested: text => floating.askRequested(text)
            onTalkRequested: floating.talkRequested()
            onSelectionMove: delta => floating.selectionMove(delta)
            onCompleteRequested: floating.completeRequested()
            onHitActivated: location => floating.hitActivated(location)
            onResultActivated: hit => floating.resultActivated(hit)
            onFileActionRequested: (hit, action) => floating.fileActionRequested(hit, action)
            onCloseRequested: floating.closeRequested()
            onSettingsRequested: floating.settingsRequested()
        }
    }

    // --- closed: the shortcut and its edge tab -------------------------------------
    Item {
        x: floating.growLeft ? parent.width - width : 0
        y: floating.growUp ? parent.height - height : 0
        width: floating.closedWidth
        height: floating.closedHeight
        clip: true
        visible: floating.reveal < 1
        opacity: 1 - floating.reveal

        Item {
            width: floating.size
            height: width
            // Slides out of its edge: sideways from a side, down from the top, up from the bottom.
            x: floating.horizontalDock ? Math.round((parent.width - width) / 2)
                : Math.round((floating.growLeft ? 1 : -1) * (1 - floating.dockSlide) * width)
            y: Math.round((parent.height - height) / 2 + (floating.horizontalDock
                ? (floating.dockEdge === "top" ? -1 : 1) * (1 - floating.dockSlide) * height : 0))
            visible: floating.dockSlide > 0
            opacity: mouse.containsMouse || mouse.pressed || floating.busy || floating.activity.recording ? 1 : floating.idleOpacity

            Behavior on opacity {
                NumberAnimation { duration: Kirigami.Units.longDuration }
            }

            Rectangle {
                anchors.fill: parent
                anchors.margins: Kirigami.Units.smallSpacing / 2
                radius: width / 2
                color: Qt.alpha(Kirigami.Theme.backgroundColor, 0.92)
                border.width: 1
                border.color: Qt.alpha(Kirigami.Theme.textColor, 0.2)
            }

            MascotIcon {
                anchors.centerIn: parent
                width: Math.round(Kirigami.Units.iconSizes.medium * floating.shortcutScale)
                height: width
                activity: floating.activity
                mascot: floating.useRobotMascot
                robotStyle: floating.session.ui.robot_style ?? "pip"
                animate: floating.session.ui.mascot_animations !== false
            }

            // Turns while Happy Bot is working on a request.
            Rectangle {
                anchors.fill: parent
                anchors.margins: Kirigami.Units.smallSpacing / 2
                radius: width / 2
                color: "transparent"
                border.width: 2
                border.color: floating.shortcutAccent
                visible: floating.busy
                opacity: 0.8

                SequentialAnimation on opacity {
                    running: floating.busy
                    loops: Animation.Infinite
                    NumberAnimation { from: 0.9; to: 0.2; duration: 800; easing.type: Easing.InOutSine }
                    NumberAnimation { from: 0.2; to: 0.9; duration: 800; easing.type: Easing.InOutSine }
                }
            }
        }

        Rectangle {
            objectName: "dockTab"
            width: floating.horizontalDock ? floating.tabHeight : floating.tabWidth * 2
            height: floating.horizontalDock ? floating.tabWidth * 2 : floating.tabHeight
            x: floating.horizontalDock ? Math.round((parent.width - width) / 2)
                : floating.growLeft ? parent.width - floating.tabWidth : -floating.tabWidth
            y: !floating.horizontalDock ? Math.round((parent.height - height) / 2)
                : floating.dockEdge === "bottom" ? parent.height - floating.tabWidth : -floating.tabWidth
            radius: floating.tabWidth
            visible: floating.docked && floating.dockSlide < 1
            opacity: (1 - floating.dockSlide) * (mouse.containsMouse || floating.activity.recording ? 1 : floating.idleOpacity)
            // Carry the note and recording light colours over from the mascot artwork.
            color: floating.activity.recording ? "#ff696b" : floating.activity.expression === "nudge" ? "#ffc463"
                : floating.shortcutAccent
            border.width: 1
            border.color: Kirigami.Theme.textColor
        }

        MouseArea {
            id: mouse

            property point pressedAt
            property point dragOrigin
            property int currentX
            property int currentY
            property bool dragging: false
            property bool held: false  // a press held still opened the menu; its release is not a click

            anchors.fill: parent
            enabled: !floating.expanded
            hoverEnabled: true
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            cursorShape: dragging ? Qt.ClosedHandCursor : Qt.PointingHandCursor

            Accessible.role: Accessible.Button
            Accessible.name: Messages.i18n("Ask Happy Bot about this application")
            Accessible.description: floating.activity.description()
            Accessible.onPressAction: floating.clicked()

            onEntered: {
                tuckDelay.stop();
                floating.dockHovered = true;
            }
            onExited: tuckDelay.restart()
            onCanceled: {
                dragging = false;
                floating.layout();
                tuckDelay.restart();
            }

            // Layer-shell coordinates are screen-relative. Add the current margins
            // to the event position so resizing a right-hand tab keeps the grab point.
            function screenPoint(event) {
                const point = mapToItem(floating.contentItem, event.x, event.y);
                const position = floating.screenPosition;
                return Qt.point(position.x + point.x, position.y + point.y);
            }

            onPressed: event => {
                pressedAt = screenPoint(event);
                dragOrigin = Qt.point(floating.shortcutX, floating.shortcutY);
                dragging = false;
                held = false;
            }
            // The menu by press and hold, for a finger (roadmap Phase 27); right-click still opens it too. It opens
            // when the finger lifts, as a right-click's does on release: the menu is its own popup window, and
            // one opened while a touch was still down came up empty (seen with a virtual touchscreen).
            onPressAndHold: event => {
                if (dragging || event.button !== Qt.LeftButton)
                    return;
                held = true;
            }
            onPositionChanged: event => {
                if (!pressed || !(pressedButtons & Qt.LeftButton)) {
                    return;
                }
                const point = screenPoint(event);
                const dx = point.x - pressedAt.x;
                const dy = point.y - pressedAt.y;
                if (!dragging && Math.abs(dx) + Math.abs(dy) < Kirigami.Units.smallSpacing * 2) {
                    return;
                }
                dragging = true;
                currentX = floating.clampX(dragOrigin.x + dx);
                currentY = floating.clampY(dragOrigin.y + dy);
                floating.place(currentX, currentY);
            }
            onReleased: event => {
                if (!containsMouse) tuckDelay.restart();
                if (dragging) {
                    dragging = false;
                    if (floating.docked) {  // onto the edge it was dropped nearest (see `edgeFor`)
                        const edge = floating.edgeFor(currentX, currentY);
                        floating.place(edge === "left" ? 0 : edge === "right" ? floating.screenWidth - floating.size : currentX,
                                       edge === "top" ? 0 : edge === "bottom" ? floating.screenHeight - floating.size : currentY);
                    } else {
                        floating.place(currentX, currentY);
                    }
                    floating.moved(currentX, currentY);
                } else if (event.button === Qt.RightButton) {
                    floating.menuByFinger = false;
                    floating.menuRequested();
                } else if (held) {
                    held = false;
                    floating.menuByFinger = event.source !== Qt.MouseEventNotSynthesized;
                    view.fingerInput = floating.menuByFinger;  // Happy Bot opens for the menu: no keyboard for a finger
                    floating.menuRequested();
                } else {
                    // Opened by a finger: the field waits for a tap, so the on-screen keyboard does not rise at once.
                    view.fingerInput = event.source !== Qt.MouseEventNotSynthesized;
                    floating.clicked();
                }
            }
        }
    }
}
