// SPDX-License-Identifier: MIT
import QtQuick
import QtTest
import "../rust/ui" as Happy

Item {
    Happy.FloatingApp {
        id: shortcut
        session: Happy.AssistantSession {
            id: client
            uiLoaded: true
            property var calls: []
            function request(method, path, body, success, failure) {
                calls.push(path)
            }
        }
    }

    TestCase {
        id: test
        name: "FloatingMotion"
        when: windowShown
        property var sizes: []
        readonly property var icon: findChild(shortcut.contentItem, "shortcutIcon")

        // Record the complete geometry at each notification, including a
        // transient rectangle between separate width and height writes.
        function recordSize() {
            sizes.push(Qt.size(shortcut.width, shortcut.height))
        }
        Connections {
            target: shortcut
            function onWidthChanged() { test.recordSize() }
            function onHeightChanged() { test.recordSize() }
        }

        function init() {
            shortcut.close()
            tryCompare(shortcut, "reveal", 0)
            shortcut.activity.apply({})
            client.autoConnect = false
            mouseMove(shortcut.contentItem, -15, -15)
            client.ui = Object.assign({}, client.ui, {
                robot_mascot: true, robot_style: "rivet", mascot_animations: true,
                floating_docked: false, floating_size: 100, floating_x: 30, floating_y: 70,
                floating_popup_x: -1, floating_popup_y: -1, first_run_skipped: true
            })
            tryVerify(() => shortcut.width === shortcut.size && shortcut.height === shortcut.size)
        }

        function test_open_data() {
            return [
                {tag: "right", x: 2000, y: 100, size: 100},
                {tag: "left", x: 0, y: 100, size: 50},
                {tag: "top", x: 240, y: 0, size: 150},
                {tag: "bottom", x: 240, y: 2000, size: 200},
                {tag: "free", x: 80, y: 70, size: 100}
            ]
        }

        function test_open(data) {
            const docked = data.tag !== "free"
            client.ui = Object.assign({}, client.ui, {
                floating_docked: docked, floating_x: data.x, floating_y: data.y,
                floating_size: data.size, robot_mascot: docked
            })
            if (docked) {
                compare(shortcut.dockEdge, data.tag)
                tryVerify(() => shortcut.tabOnly && shortcut.width === shortcut.closedWidth
                          && shortcut.height === shortcut.closedHeight)
            }
            mouseMove(shortcut.contentItem, shortcut.width / 2, shortcut.height / 2)
            tryCompare(shortcut, "width", shortcut.size)
            tryCompare(shortcut, "height", shortcut.size)
            tryVerify(() => icon.visible)
            sizes = []
            // Start a new polling interval so a periodic read can't coincide with the click.
            client.autoConnect = true
            client.calls = []
            mouseClick(shortcut.contentItem, 5, 5)
            verify(shortcut.expanded)
            for (const path of ["/context/app", "/health", "/conversations", "/sound/play"])
                compare(client.calls.filter(p => p === path).length, 1, path)
            tryVerify(() => !icon.visible)
            tryCompare(shortcut, "reveal", 1)
            tryVerify(() => sizes.length > 0 && shortcut.width === shortcut.openWidth
                      && shortcut.height === shortcut.openHeight)
            const target = Qt.size(shortcut.openWidth, shortcut.openHeight)
            for (const size of sizes) compare(size, target)
            compare(shortcut.page.nativeLook, !docked)
            tryCompare(findChild(shortcut.page, "assistantSearchField"), "activeFocus", true)
            mouseMove(shortcut.contentItem, -15, -15)
            sizes = []
            keyClick(Qt.Key_Escape)
            tryCompare(shortcut, "expanded", false)
            tryCompare(shortcut, "reveal", 0)
            tryVerify(() => sizes.length > 0 && shortcut.width === shortcut.closedWidth
                      && shortcut.height === shortcut.closedHeight)
            for (const size of sizes) compare(size, Qt.size(shortcut.closedWidth, shortcut.closedHeight))
        }

        function test_reopenDuringFade() {
            client.ui = Object.assign({}, client.ui, { floating_popup_x: 25, floating_popup_y: 36 })
            shortcut.openForApplication()
            tryCompare(shortcut, "reveal", 1)
            tryCompare(shortcut, "width", shortcut.openWidth)
            shortcut.close()
            wait(32)
            const progress = shortcut.reveal
            shortcut.openForApplication()
            if (progress > 0) compare(shortcut.reveal, progress)
            tryCompare(shortcut, "reveal", 1)
            // The saved place, held on a screen the popup may fill (the double-size run is 400 px wide).
            tryCompare(shortcut, "screenPosition",
                       Qt.point(Math.min(25, shortcut.screenWidth - shortcut.openWidth),
                                Math.min(36, shortcut.screenHeight - shortcut.openHeight)))
            verify(!icon.visible)
            shortcut.close()
            shortcut.open()
            shortcut.close()
            tryCompare(shortcut, "width", shortcut.size)
            tryVerify(() => icon.visible)
        }

        function test_activityKeepsLogoSquare() {
            for (const snapshot of [{busy: true}, {low_memory: true}]) {
                shortcut.activity.apply(snapshot)
                for (let i = 0; i < 8; ++i) {
                    wait(16)
                    const corner = icon.mapToItem(shortcut.contentItem, 0, 0)
                    const end = icon.mapToItem(shortcut.contentItem, icon.width, icon.height)
                    fuzzyCompare(end.x - corner.x, icon.width, 0.01)
                    fuzzyCompare(end.y - corner.y, icon.height, 0.01)
                }
            }
        }
    }
}
