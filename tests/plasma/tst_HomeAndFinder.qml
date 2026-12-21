// Load the Rust popup with a synthetic profile and result set, open the file
// finder and return Home, for Pip, Rivet and Native. Checks that the field, Back,
// result rows, drawer handle and every Home tile are visible and start inside the page, and
// that the tiles follow the saved 4 x 2 grid. No daemon or real index is used.
import QtQuick
import QtTest
import org.kde.kirigami as Kirigami
import "../rust/ui" as Rewrite

Item {
    id: fixture
    width: 1200
    height: 640
    function i18n(message, a, b) { return message.replace("%1", a).replace("%2", b) }
    function i18np(one, many, n) { return i18n(n === 1 ? one : many, n) }
    function i18nc(context, message, a) { return i18n(message, a) }
    readonly property var hits: ["Tax return.pdf", "Tax notes.txt"].map((title, i) => ({
        id: String(i), kind: "file", title: title, location: Rewrite.Look.homePath + "/Finance/" + title
    }))
    Rewrite.AssistantSession {
        id: client
        autoConnect: false
        uiLoaded: true
        status: "idle"
    }
    Rewrite.AssistantPage {
        id: page
        session: client
    }

    TestCase {
        name: "HomeAndFinder"
        when: windowShown
        function placed(name) {
            const item = findChild(page, name)
            verify(!!item && item.visible, name + " missing")
            const at = item.mapToItem(page, 0, 0)
            verify(item.width > 0 && item.height > 0, name + " has no size")
            // At QT_SCALE_FACTOR=2 the bottom field overhangs the page by part of
            // its height, as it did in Happy Bot KDE, so only the start and width
            // are bounded.
            verify(at.x >= -1 && at.y >= -1 && at.x + item.width <= page.width + 1 && at.y < page.height,
                   name + " lies outside the page " + JSON.stringify([at.x, at.y, item.width, item.height, page.width, page.height]))
            return {x: at.x, y: at.y, width: item.width, height: item.height}
        }
        function test_finderAndBack_data() {
            return [{tag: "Pip", style: "pip", mascot: true}, {tag: "Rivet", style: "rivet", mascot: true},
                    {tag: "Native", style: "rivet", mascot: false}]
        }
        function test_finderAndBack(data) {
            const tiles = ["calendar", "quick", "pictures", "system", "files", "web", "calculate", "help"]
            const cells = {field: [0, 2, 4, 1]}
            tiles.forEach((id, i) => cells[id] = [i % 4, Math.floor(i / 4), 1, 1])
            client.ui = Object.assign({}, client.ui, {
                robot_style: data.style, robot_mascot: data.mascot, start_greeting: false,
                start_screen: tiles, start_grid: [4, 2], start_screen_places: cells, start_field: true
            })
            client.finder = "files"
            page.setInput("tax")
            client.fileHits = fixture.hits
            client.searchedText = "tax"
            verify(waitForRendering(page))
            compare(page.nativeLook, !data.mascot)
            placed("assistantSearchField")
            placed("assistantBack")
            const first = placed("resultRow-0")
            const second = placed("resultRow-1")
            verify(second.y >= first.y + first.height - 1)

            page.clearInput()
            client.stopFinding()
            tryCompare(page, "welcomeVisible", true)
            verify(waitForRendering(page))
            placed("assistantSearchField")
            placed("drawerHandle")
            const at = tiles.map(key => placed("startTile-" + key))
            for (let i = 0; i < tiles.length; ++i) {
                const column = i % 4
                if (column > 0) {
                    verify(Math.abs(at[i].y - at[i - 1].y) <= 1, tiles[i] + " leaves its row")
                    verify(at[i].x >= at[i - 1].x + at[i - 1].width - 1, tiles[i] + " overlaps its neighbour")
                }
                if (i >= 4) {
                    verify(Math.abs(at[i].x - at[i - 4].x) <= 1, tiles[i] + " leaves its column")
                    verify(at[i].y >= at[i - 4].y + at[i - 4].height - 1, tiles[i] + " overlaps the row above")
                }
            }
        }
    }
}
