import QtQuick
import QtTest
import "../ui" as Happy
import "../ui/homeLayout.js" as Layout

Item {
    id: fixture
    width: 540
    height: 470
    property var prefs: ({})
    Happy.SearchSession {
        id: session
        enabled: false
        health: ({ui: fixture.prefs, status: "idle"})
    }
    Happy.SearchPage {
        id: page
        anchors.fill: parent
        session: session
    }
    TestCase {
        name: "SavedHome"
        when: windowShown

        function cleanup() {
            page.back()
            session.theme.preview = ""
            fixture.width = 540
            fixture.height = 470
            fixture.prefs = {}
        }

        function test_customPositions() {
            const tiles = ["tasks", "mascot", "system", "quick", "calendar", "web", "calculate", "files"]
            const places = {field: [0, 2, 4, 1]}
            tiles.forEach((id, i) => places[id] = [i % 4, Math.floor(i / 4), 1, 1])
            fixture.prefs = {start_screen: tiles, start_grid: [4, 2], start_field: true,
                             start_greeting: false, start_screen_places: places, robot_style: "orbit"}
            tryCompare(page.homeGrid, "columns", 4)
            const files = findChild(page, "tile-files")
            const tasks = findChild(page, "tile-tasks")
            verify(!findChild(page, "greetingPortrait").visible)
            tryVerify(() => files.width > 0 && files.height > 0)
            const filePos = files.mapToItem(page, 0, 0)
            const taskPos = tasks.mapToItem(page, 0, 0)
            const field = page.bar.mapToItem(page, 0, 0)
            verify(filePos.y > taskPos.y && filePos.x > taskPos.x)
            verify(field.y > filePos.y + files.height)
            verify(field.y + page.bar.height < page.height)
            compare(page.bar.parent, page.homeGrid.fieldSlot)
            compare(page.theme.style, "orbit")
            session.theme.preview = "native"
            verify(page.homeGrid.theme.nativeLook && page.bar.theme.nativeLook)
            fixture.width = 355
            tryCompare(page.homeGrid, "columns", 1)
            tryVerify(() => page.bar.width > 270)
            verify(page.homeGrid.contentHeight > page.homeGrid.height)
            verify(page.bar.mapToItem(page, 0, 0).y < tasks.mapToItem(page, 0, 0).y)
            fixture.width = 540
        }
        function test_fallbacksAndSpans() {
            const slots = Layout.place(["field", "web", "files", "calendar"],
                {web: [1, 1, 2, 2], calendar: [2, 1, 1, 1]}, 4, 3)
            compare(slots.field, [0, 0, 4, 1])
            compare(slots.web, [1, 1, 2, 2])
            compare(slots.files, [0, 1, 1, 1])
            compare(slots.calendar, [3, 1, 1, 1])
            const split = Layout.place(["field", "files", "calendar"],
                {files: [0, 0, 1, 1], calendar: [1, 1, 1, 1]}, 2, 2)
            compare(split.field, [1, 0, 1, 1])
        }
        function test_tuckedInput() {
            fixture.prefs = {start_field: false, start_greeting: false,
                             start_screen: ["files", "quick"], start_grid: [2, 1]}
            page.takeFocus()
            tryCompare(page, "homeVisible", true)
            tryCompare(page.bar.input, "activeFocus", true)
            compare(page.homeGrid.fieldSlot.height, 0)
            compare(page.homeGrid.places.files, [0, 0, 1, 1])
            verify(findChild(page, "tile-files").visible)
            verify(page.implicitWidth < page.fullWidth)
            fixture.width = page.implicitWidth
            compare(page.homeGrid.columns, 2)
            keyClick("c")
            tryCompare(page, "homeVisible", false)
            compare(page.bar.text, "c")
            tryCompare(page.bar.input, "activeFocus", true)
            keyClick(Qt.Key_Escape)
            tryCompare(page, "homeVisible", true)
            keyClick(Qt.Key_L, Qt.ControlModifier)
            tryCompare(page, "homeVisible", false)
            tryCompare(page.bar.input, "activeFocus", true)
            mouseClick(findChild(page, "assistantBack"))
            tryCompare(page, "homeVisible", true)
            fixture.prefs = {start_field: false, start_greeting: false, start_screen: []}
            tryCompare(page, "homeVisible", false)
            verify(!findChild(page, "assistantBack").visible)
        }
        function test_revealBeforeSelectingRecent() {
            session.state.reset("", true)
            session.state.receive(session.state.revision, false,
                                  [{kind: "file", id: "recent", location: "/tmp/Note", title: "Note"}], "")
            page.takeFocus()
            tryCompare(page.bar.input, "activeFocus", true)
            verify(page.homeVisible)
            keyClick(Qt.Key_Down)
            tryCompare(page, "homeVisible", false)
            compare(session.state.selected.id, "recent")
            verify(page.results.visible)
        }
        function test_scrollRoomSurvivesResize() {
            fixture.prefs = {start_screen: ["files", "web", "help", "quick", "calendar"],
                             start_greeting: false}
            fixture.height = 300
            const home = page.homeGrid
            tryVerify(() => home.scrollRoom >= page.theme.unit)
            const originalWidth = home.cellWidth
            const last = findChild(page, "tile-quick")
            verify(last.mapToItem(home, last.width, 0).x <= home.width - home.scrollRoom)
            fixture.height = 470
            tryVerify(() => !home.overflowing)
            compare(home.cellWidth, originalWidth)
            page.finder = true
            tryCompare(home, "scrollRoom", 0)
            page.back()
            tryVerify(() => home.cellWidth > originalWidth)
        }
        function test_recentChipsAndLongList() {
            page.finder = true
            const list = findChild(page, "resultList")
            const files = Array.from({length: 12}, (_, i) => ({
                id: String(i), kind: "file", title: "Same.txt", location: "/folder" + i + "/Same.txt"
            }))
            session.state.reset("", true)
            session.state.receive(session.state.revision, false, files.slice(0, 2), "")
            tryVerify(() => !!list.itemAtIndex(0))
            verify(list.itemAtIndex(0).chip)
            verify(list.itemAtIndex(1).heading.includes("folder1"))
            verify(!list.itemAtIndex(1).highlighted)
            session.state.reset("same", true)
            session.state.receive(session.state.revision, true, files, "")
            session.state.receive(session.state.revision, false, [], "")
            tryVerify(() => !!list.itemAtIndex(11))
            for (let i = 0; i < 11; ++i) session.state.move(1)
            compare(session.state.selectedIndex, 11)
            tryVerify(() => list.contentHeight > list.height)
            tryVerify(() => list.contentY > 0)
            const bottom = list.itemAtIndex(11).mapToItem(list, 0, list.itemAtIndex(11).height).y
            verify(bottom <= list.height + 1)
            const ask = findChild(page, "askRow")
            verify(ask.visible && ask.y >= list.height)
            session.state.move(1)
            verify(ask.highlighted)
            session.state.move(1)
            tryVerify(() => list.contentY <= list.itemAtIndex(0).height)
        }
    }
}
