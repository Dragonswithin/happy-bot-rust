// Load both popups with the same synthetic profile and result set. The KDE
// session does not need a daemon or a real index to lay out these pages.
import QtQuick
import QtTest
import org.kde.kirigami as Kirigami
import "../contents/ui" as Original
import "../rust/ui" as Rewrite

Item {
    id: fixture
    width: 1200
    height: 640
    function i18n(message, a, b) { return message.replace("%1", a).replace("%2", b) }
    function i18np(one, many, n) { return i18n(n === 1 ? one : many, n) }
    function i18nc(context, message, a) { return i18n(message, a) }
    readonly property var hits: ["Tax return.pdf", "Tax notes.txt"].map((title, i) => ({
        id: String(i), kind: "file", title: title, location: client.presentation.home + "/Finance/" + title
    }))
    Original.AssistantSession {
        id: reference
        configuredUrl: "http://127.0.0.1:9"
    }
    Original.ResultsView {
        id: original
        session: reference
        fieldAtBottom: true
        useRobotMascot: reference.ui.robot_mascot
    }
    Rewrite.SearchSession {
        id: client
        enabled: false
        health: ({status: "idle", ui: reference.ui})
        theme.unit: Kirigami.Units.gridUnit
        theme.gap: Kirigami.Units.smallSpacing
        theme.corner: Kirigami.Units.cornerRadius
        theme.smallFont: Kirigami.Theme.smallFont
    }
    Rewrite.SearchPage {
        id: page
        x: fixture.width / 2
        session: client
        pinnable: true
        height: Math.min(implicitHeight, Math.max(theme.unit * 12, Screen.height - theme.unit * 4))
    }

    TestCase {
        name: "HomeAndFinder"
        when: windowShown
        function compareControl(oldName, current, tolerance) {
            const old = findChild(original, oldName)
            verify(!!old && old.visible, oldName + " missing in KDE")
            verify(!!current && current.visible, oldName + " missing in Rust")
            const before = old.mapToItem(original, 0, 0)
            const after = current.mapToItem(page, 0, 0)
            for (const [key, a, b] of [["left", before.x, after.x], ["top", before.y, after.y],
                     ["width", old.width, current.width], ["height", old.height, current.height]]) {
                verify(Math.abs(a - b) <= tolerance, oldName + " " + key + " " + a + " / " + b)
            }
        }
        function test_finderAndBack_data() {
            return [{tag: "Pip", mascot: true}, {tag: "Native", mascot: false}]
        }
        function test_finderAndBack(data) {
            const tiles = ["calendar", "quick", "pictures", "system", "files", "web", "calculate", "help"]
            const cells = {field: [0, 2, 4, 1]}
            tiles.forEach((id, i) => cells[id] = [i % 4, Math.floor(i / 4), 1, 1])
            reference.uiLoaded = true
            reference.status = "idle"
            reference.needsSetup = false
            reference.ui = Object.assign({}, reference.ui, {
                robot_style: "pip", robot_mascot: data.mascot, start_greeting: false,
                start_screen: tiles, start_grid: [4, 2], start_screen_places: cells, start_field: true
            })
            reference.finder = "files"
            original.setInput("tax")
            original.selectedIndex = 0
            reference.fileHits = fixture.hits
            reference.searchedText = "tax"
            reference.searching = false
            page.bar.input.text = "tax"
            client.state.reset("tax", true)
            client.state.receive(client.state.revision, true, fixture.hits, "")
            client.state.receive(client.state.revision, false, [], "")
            verify(waitForRendering(page))
            compare(page.width, original.width)
            compare(page.height, original.height)
            compare(page.theme.nativeLook, !data.mascot)
            compareControl("assistantSearchField", page.bar.input, 3)
            compareControl("assistantBack", findChild(page, "assistantBack"), 3)
            compareControl("resultRow-0", findChild(page, "searchRow0"), 3)

            reference.finder = ""
            reference.fileHits = []
            reference.searchedText = ""
            original.clearInput()
            original.selectedIndex = -1
            page.back()
            tryCompare(page, "homeVisible", true)
            verify(waitForRendering(page))
            compare(page.width, original.width)
            verify(Math.abs(page.height - original.height) <= 1)
            compareControl("assistantSearchField", page.bar.input, 1)
            compareControl("drawerHandle", findChild(page, "drawerHandle"), 1)
            for (const key of tiles)
                compareControl("startTile-" + key, findChild(page, "tile-" + key), 1)
        }
    }
}
