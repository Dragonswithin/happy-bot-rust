import QtQuick
import QtTest
import "../ui" as Happy

Item {
    id: fixture
    width: 540
    height: 470
    Happy.AssistantSession { id: session; autoConnect: false }
    Happy.AssistantPage { id: page; anchors.fill: parent; session: session }
    TestCase {
        name: "SavedHome"
        when: windowShown
        readonly property var field: findChild(page, "assistantSearchField")
        function cleanup() {
            page.parkChat()
            fixture.width = 540
        }
        function test_customPositions() {
            const tiles = ["tasks", "mascot", "system", "quick", "calendar", "web", "calculate", "files"]
            const places = {field: [0, 2, 4, 1]}
            tiles.forEach((id, i) => places[id] = [i % 4, Math.floor(i / 4), 1, 1])
            session.ui = Object.assign({}, session.ui, {start_screen: tiles, start_grid: [4, 2], start_field: true,
                             start_greeting: false, start_screen_places: places, robot_style: "orbit"})
            tryVerify(() => !!findChild(page, "startTile-files"))
            const files = findChild(page, "startTile-files")
            const tasks = findChild(page, "startTile-tasks")
            tryVerify(() => files.width > 0 && files.height > 0)
            verify(waitForRendering(page))
            const filePos = files.mapToItem(page, 0, 0)
            const taskPos = tasks.mapToItem(page, 0, 0)
            const pos = field.mapToItem(page, 0, 0)
            verify(filePos.y > taskPos.y && filePos.x > taskPos.x)
            verify(pos.y > filePos.y + files.height)
            verify(pos.y + field.height < page.height, [pos.y, field.height, page.height].join("/"))
            compare(page.robotStyle, "orbit")
            session.ui = Object.assign({}, session.ui, {robot_mascot: false})
            verify(page.nativeLook && field.nativeLook)
            fixture.width = 355
            tryVerify(() => field.width > 230)
        }
        function test_tuckedInput() {
            session.ui = Object.assign({}, session.ui, {start_field: false, start_greeting: false,
                             start_screen: ["files", "quick"], start_grid: [2, 1], start_screen_places: {}})
            page.takeFocus()
            tryCompare(page, "fieldTucked", true)
            tryCompare(field, "activeFocus", true)
            verify(findChild(page, "startTile-files").visible)
            keyClick("c")
            tryCompare(page, "fieldTucked", false)
            compare(field.text, "c")
            tryCompare(field, "activeFocus", true)
            keyClick(Qt.Key_Escape)
            tryCompare(page, "fieldTucked", true)
            keyClick(Qt.Key_L, Qt.ControlModifier)
            tryCompare(page, "filesVisible", true)
            tryCompare(field, "activeFocus", true)
            mouseClick(findChild(page, "assistantBack"))
            tryCompare(page, "welcomeVisible", true)
        }
    }
}
