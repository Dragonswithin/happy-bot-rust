// SPDX-License-Identifier: MIT
// FloatingButton.qml, the floating shortcut: the conversation list opens to the left without moving the chat;
// the window grows from one edge; docked, it rests as a tab that hover (or a press) brings out and leaving tucks
// away, its menu opening on a right-click or a held press (a finger) without also opening Happy Bot; a drag
// across the desktop moves it to the other edge, and to the top or bottom only near them; it shows again after
// the compositor closes its surface; a click opens Happy Bot.
import QtQuick
import QtTest
import org.kde.layershell as LayerShell
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    function i18n(message) { return message; }
    function i18np(single, plural, count) { return count === 1 ? single : plural; }
    function i18nc(context, message) { return message; }

    // Like plasmawindowed, the host is visible at launch and hidden while the shortcut runs.
    Window {
        id: host
        visible: true
        width: 100
        height: 100

        HappyBot.FloatingButton {
            id: shortcut
            session: HappyBot.AssistantSession { configuredUrl: "http://127.0.0.1:9" }
            activity: HappyBot.IconActivity {}
            useRobotMascot: session.ui.robot_mascot
            onClicked: open()
            onCloseRequested: close()
            onMenuRequested: menuOpen = true
            onMoved: (x, y) => { posX = x; posY = y; }
        }
    }

    SignalSpy { id: clicks; target: shortcut; signalName: "clicked" }
    SignalSpy { id: menus; target: shortcut; signalName: "menuRequested" }
    SignalSpy { id: moves; target: shortcut; signalName: "moved" }

    TestCase {
        name: "FloatingDock"
        when: windowShown

        function setMode(docked, percent) {
            shortcut.session.ui = Object.assign({}, shortcut.session.ui, {
                floating_docked: docked, floating_size: percent
            });
        }

        function leave() {
            mouseMove(shortcut.contentItem, -15, -15);
        }

        function leftMargin() {
            const layer = shortcut.LayerShell.Window;
            return layer.anchors & LayerShell.Window.AnchorRight
                ? shortcut.screenWidth - shortcut.width - layer.margins.right : layer.margins.left;
        }

        function init() {
            shortcut.close();
            shortcut.posX = -1;  // each test starts from the default place, not where the last one left it
            shortcut.posY = -1;
            shortcut.session.showingSystem = false;
            shortcut.popupPosition = Qt.point(-1, -1);
            shortcut.heightInGridUnits = 26;
            shortcut.menuOpen = false;
            leave();
            setMode(false, 100);
            tryCompare(shortcut, "width", shortcut.size);
            clicks.clear();
            menus.clear();
            moves.clear();
        }

        function findView(item) {
            if (item.historyOpen !== undefined && item.sidebarVisible !== undefined) return item;
            for (const child of item.children) {
                const found = findView(child);
                if (found) return found;
            }
            return null;
        }

        // The conversation list slides out to the left: the chat itself does not move when it opens or closes.
        function test_conversationListOpensLeftWithoutMovingTheChat() {
            const wide = shortcut.widthInGridUnits;
            const placed = shortcut.posX;
            shortcut.widthInGridUnits = 16;  // with the button on the right, room on the left for the list
            shortcut.posX = shortcut.screenWidth - shortcut.size - 20;
            shortcut.open();
            tryCompare(shortcut, "reveal", 1);
            const view = findView(shortcut.contentItem);
            verify(!!view && !view.sidebarVisible);
            // The chat is never narrower than Home's fingertip-sized cards need (ResultsView.qml `setWidth`), so
            // the chat and the list together can be wider than the test's 800 px screen: then the window has to
            // move to fit, and there is nothing to check here.
            if (shortcut.width + view.sidebarWidth > shortcut.screenWidth) {
                shortcut.close();
                shortcut.widthInGridUnits = wide;
                shortcut.posX = placed;
                skip("the chat and the list are wider together than this screen");
            }
            const chatLeft = () => shortcut.screenPosition.x + shortcut.leftExtra;
            const before = chatLeft();
            const narrow = shortcut.width;
            // Anchored by its right edge, so opening the list changes only the window's size, never its margin:
            // a margin moved ahead of the new frame flickered (the maintainer's recording, 2026-11-30).
            const layer = shortcut.LayerShell.Window;
            verify(layer.anchors & LayerShell.Window.AnchorRight);
            const rightMargin = layer.margins.right;
            view.historyOpen = true;
            compare(layer.margins.right, rightMargin);  // at once, before the window has its new size
            tryVerify(() => view.sidebarVisible && shortcut.width > narrow);
            compare(shortcut.leftExtra, view.sidebarShownWidth);
            compare(chatLeft(), before);
            compare(layer.margins.right, rightMargin);
            view.historyOpen = false;
            compare(layer.margins.right, rightMargin);
            tryCompare(shortcut, "width", narrow);
            compare(shortcut.leftExtra, 0);
            compare(chatLeft(), before);
            shortcut.close();
            shortcut.widthInGridUnits = wide;
            shortcut.posX = placed;
        }

        function test_expandsFromOneEdge_data() {
            return [{tag: "room-above", top: 160, up: true},
                    {tag: "near-screen-top", top: 10, up: false}];
        }

        function test_expandsFromOneEdge(data) {
            // A short start screen, so the file finder (which keeps the height setting) is taller and the window has to
            // grow (from one edge).
            const buttons = shortcut.session.ui.start_screen;
            shortcut.session.ui = Object.assign({}, shortcut.session.ui, {start_screen: ["files"]});
            shortcut.heightInGridUnits = 22;
            shortcut.popupPosition = Qt.point(20, data.top);
            shortcut.open();
            tryVerify(() => shortcut.reveal === 1 && shortcut.height === shortcut.openHeight);
            const initialHeight = shortcut.height;
            compare(shortcut.screenPosition.y, data.top);

            shortcut.session.finder = "files";
            tryVerify(() => shortcut.height > initialHeight);
            if (data.up)
                tryVerify(() => shortcut.screenPosition.y + shortcut.height === data.top + initialHeight);
            else
                compare(shortcut.screenPosition.y, data.top);

            const back = findChild(shortcut.contentItem, "assistantBack");
            verify(back && back.visible);
            // Back is at the bottom left whichever way the window opens (the maintainer, 2026-11-30).
            const backPosition = () => back.mapToItem(shortcut.contentItem, 0, 0);
            tryVerify(() => backPosition().x < shortcut.width / 4);
            tryVerify(() => backPosition().y + back.height > shortcut.height * 0.9);

            shortcut.session.stopFinding();
            tryCompare(shortcut, "height", initialHeight);
            tryVerify(() => shortcut.screenPosition.y === data.top);
            shortcut.session.ui = Object.assign({}, shortcut.session.ui, {start_screen: buttons});
        }

        function test_hoverAndRetract_data() {
            return [
                { tag: "left-small", right: false, percent: 50 },
                { tag: "right", right: true, percent: 100 },
                { tag: "right-large", right: true, percent: 200 }
            ];
        }

        function test_hoverAndRetract(data) {
            shortcut.posX = Math.round(shortcut.screenWidth * (data.right ? 0.7 : 0.2));
            shortcut.posY = 100;
            setMode(true, data.percent);
            tryVerify(() => shortcut.width === shortcut.tabReach && shortcut.height === shortcut.tabLength);
            const tabWidth = shortcut.width;
            const tabHeight = shortcut.height;
            verify(tabWidth > 0 && tabHeight > tabWidth);
            tryVerify(() => leftMargin() === (data.right ? shortcut.screenWidth - tabWidth : 0));
            tryVerify(() => Math.abs(shortcut.LayerShell.Window.margins.top + tabHeight / 2
                                    - shortcut.posY - shortcut.size / 2) <= 0.5);

            mouseMove(shortcut.contentItem, Math.floor(tabWidth / 2), Math.floor(tabHeight / 2));
            tryCompare(shortcut, "width", shortcut.size);
            tryCompare(shortcut, "height", shortcut.size);
            tryVerify(() => leftMargin() === (data.right ? shortcut.screenWidth - shortcut.size : 0));
            tryVerify(() => shortcut.LayerShell.Window.margins.top === shortcut.posY);
            verify(!shortcut.expanded);

            mouseClick(shortcut.contentItem, shortcut.size / 2, shortcut.size / 2, Qt.RightButton);
            compare(menus.count, 1);
            compare(clicks.count, 0);
            // A finger held still opens the same menu, and is not also a click (roadmap Phase 27).
            const touch = touchEvent(shortcut.contentItem);
            touch.press(0, shortcut.contentItem, shortcut.size / 2, shortcut.size / 2).commit();
            wait(Qt.styleHints.mousePressAndHoldInterval + 200);
            touch.release(0, shortcut.contentItem, shortcut.size / 2, shortcut.size / 2).commit();
            tryCompare(menus, "count", 2);
            compare(clicks.count, 0);
            verify(shortcut.menuByFinger);  // main.qml opens Happy Bot and shows the menu inside it
            leave();
            wait(500);
            compare(shortcut.width, shortcut.size);
            shortcut.menuOpen = false;
            tryCompare(shortcut, "width", tabWidth);
            tryCompare(shortcut, "height", tabHeight);  // small, the resting width can equal the shortcut's
            compare(moves.count, 0);

            setMode(false, data.percent);
            tryCompare(shortcut, "width", shortcut.size);
            tryVerify(() => leftMargin() === shortcut.posX);
            tryVerify(() => shortcut.LayerShell.Window.margins.top === shortcut.posY);
        }

        // Resting docked, the surface is a fingertip (Look.touchTarget) but the tab drawn in it stays thin.
        function test_aRestingTabIsFingerWideButDrawnThin() {
            shortcut.posX = 20;
            shortcut.posY = 70;
            setMode(true, 100);
            tryVerify(() => shortcut.width === shortcut.tabReach);
            verify(shortcut.tabReach >= Math.min(shortcut.size, HappyBot.Look.touchTarget));
            verify(shortcut.height >= HappyBot.Look.touchTarget);
            const tab = findChild(shortcut.contentItem, "dockTab");
            compare(tab.width, shortcut.tabWidth * 2);  // half of it past the screen edge
            verify(shortcut.tabWidth <= 8);
        }

        function test_dragAcrossDesktopSnapsToOtherEdge() {
            shortcut.posX = 20;
            shortcut.posY = 70;
            setMode(true, 100);
            tryVerify(() => shortcut.width === shortcut.tabReach);  // a fingertip wide, drawn thin
            const tabWidth = shortcut.width;
            mouseMove(shortcut.contentItem, tabWidth / 2, shortcut.height / 2);
            tryCompare(shortcut, "width", shortcut.size);
            const center = shortcut.size / 2;
            const offsetX = Math.round(shortcut.screenWidth * 0.7);
            mousePress(shortcut.contentItem, center, center);
            mouseMove(shortcut.contentItem, center + offsetX, center + 60, -1, Qt.LeftButton);
            // The layer surface follows the pointer, which is centered in the button again.
            mouseRelease(shortcut.contentItem, center, center);
            compare(moves.count, 1);
            compare(moves.signalArguments[0][0], offsetX);
            compare(moves.signalArguments[0][1], 130);
            compare(clicks.count, 0);
            leave();
            tryCompare(shortcut, "width", tabWidth);
            tryVerify(() => leftMargin() === shortcut.screenWidth - tabWidth);
        }

        function topMargin() {
            const layer = shortcut.LayerShell.Window;
            return layer.anchors & LayerShell.Window.AnchorBottom
                ? shortcut.screenHeight - shortcut.height - layer.margins.bottom : layer.margins.top;
        }

        // Near the top or bottom edge (within `edgeZone`, nearer than a side) it docks there: the tab
        // lies along the edge and the shortcut slides out of it.
        function test_docksOnTheTopAndBottomEdges_data() {
            return [{tag: "top", bottom: false}, {tag: "bottom", bottom: true}];
        }
        function test_docksOnTheTopAndBottomEdges(data) {
            shortcut.posX = Math.round(shortcut.screenWidth / 2);
            shortcut.posY = data.bottom ? shortcut.screenHeight - shortcut.size - 10 : 10;  // inside `edgeZone`
            setMode(true, 100);
            compare(shortcut.dockEdge, data.bottom ? "bottom" : "top");
            tryVerify(() => shortcut.height === shortcut.tabReach && shortcut.width > shortcut.height);  // lying along the edge
            const tabHeight = shortcut.height;
            tryVerify(() => topMargin() === (data.bottom ? shortcut.screenHeight - tabHeight : 0));
            tryVerify(() => Math.abs(leftMargin() + shortcut.width / 2 - shortcut.posX - shortcut.size / 2) <= 0.5);
            mouseMove(shortcut.contentItem, Math.floor(shortcut.width / 2), Math.floor(tabHeight / 2));
            tryCompare(shortcut, "height", shortcut.size);
            tryVerify(() => topMargin() === (data.bottom ? shortcut.screenHeight - shortcut.size : 0));
            verify(!shortcut.expanded);
            leave();
            tryCompare(shortcut, "height", tabHeight);
        }

        // A side is kept when the button is as near a side as the top, or further from the top than `edgeZone`.
        function test_aSideIsKeptAwayFromTheTopAndBottom() {
            compare(shortcut.edgeFor(30, 30), "left");  // as near the side as the top
            compare(shortcut.edgeFor(Math.round(shortcut.screenWidth * 0.3), shortcut.edgeZone + 1), "left");
            compare(shortcut.edgeFor(Math.round(shortcut.screenWidth * 0.3), 5), "top");
            compare(shortcut.edgeFor(shortcut.screenWidth - shortcut.size - 40, shortcut.screenHeight - shortcut.size - 2), "bottom");
        }

        function test_showsAgainAfterTheSurfaceIsClosed_data() {
            return [{tag: "free", docked: false}, {tag: "docked", docked: true}];
        }

        function test_showsAgainAfterTheSurfaceIsClosed(data) {
            shortcut.posX = data.docked ? shortcut.screenWidth - shortcut.size : 112;
            shortcut.posY = 100;
            setMode(data.docked, 100);
            tryCompare(shortcut, "width", data.docked ? shortcut.tabReach : shortcut.size);
            const ui = shortcut.session.ui;
            shortcut.session.ui = Object.assign({}, ui, {robot_mascot: true, robot_style: "rivet"});
            host.hide();
            try {
                // A screen can reconnect several times. Each time the old surface closes, Qt hides the window.
                for (let cycle = 0; cycle < 2; ++cycle) {
                    shortcut.hide();
                    verify(!shortcut.visible);
                    tryCompare(shortcut, "visible", true, 2000);
                    verify(!host.visible);
                    compare(leftMargin(), data.docked ? shortcut.screenWidth - shortcut.width : shortcut.posX);
                    compare(moves.count, 0);
                }
                mouseClick(shortcut.contentItem, shortcut.width / 2, shortcut.height / 2);
                tryCompare(shortcut, "reveal", 1);
                const view = findView(shortcut.contentItem);
                compare(view.accent, HappyBot.Look.robotDesign("rivet").accent);
                shortcut.session.ui = Object.assign({}, ui, {robot_mascot: false});
                verify(view.nativeLook);
                const closeButton = findChild(view, "assistantClose");
                mouseClick(closeButton);
                tryCompare(shortcut, "reveal", 0);
                verify(shortcut.visible);
                verify(!host.visible);
            } finally {
                shortcut.session.ui = ui;
                host.show();
            }
        }

        function test_clickOpensAndLeavingKeepsAssistantOpen() {
            shortcut.posX = 30;
            shortcut.posY = 30;
            setMode(true, 100);
            tryVerify(() => shortcut.width === shortcut.tabReach);  // a fingertip wide, drawn thin
            const tabWidth = shortcut.width;
            mouseMove(shortcut.contentItem, tabWidth / 2, shortcut.height / 2);
            tryCompare(shortcut, "width", shortcut.size);
            mouseClick(shortcut.contentItem, shortcut.width / 2, shortcut.height / 2);
            compare(clicks.count, 1);
            verify(shortcut.expanded);
            leave();
            tryCompare(shortcut, "width", shortcut.openWidth);
            tryCompare(shortcut, "height", shortcut.openHeight);
            shortcut.close();
            tryCompare(shortcut, "width", tabWidth);
        }
    }
}
