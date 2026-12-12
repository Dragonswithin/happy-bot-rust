import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 690
    height: 500
    Happy.AssistantSession { id: client }
    Happy.AssistantPage { id: page; anchors.fill: parent; session: client }
    TestCase {
        name: "SharedSearchPage"
        when: windowShown
        SignalSpy { id: opened; target: page; signalName: "activatedResult" }
        readonly property var field: findChild(page, "assistantSearchField")
        function init() {
            tryCompare(client, "uiLoaded", true)
            page.parkChat()
            page.takeFocus()
            tryVerify(() => field.activeFocus)
            opened.clear()
        }
        function typeQuery(text = "tax return") {
            for (const c of text) keyClick(c)
        }
        function waitForMatches() {
            tryVerify(() => client.searchedText === "tax return" && !client.searching)
            compare(client.searchError, "")
            compare(client.fileHits.length, 3)
            compare(page.selectedIndex, 0)
            verify(field.activeFocus)
        }
        function test_1_fastEnter() {
            typeQuery()
            keyClick(Qt.Key_Return)
            tryCompare(opened, "count", 1)
            compare(field.text, "")
            tryVerify(() => field.activeFocus)
            client.startFinding("files")
            tryVerify(() => client.hits.some(h => h.title === "2024 Tax Return.pdf"))
            compare(page.selectedIndex, -1)
        }
        function test_2_keyboard() {
            typeQuery()
            waitForMatches()
            keyClick(Qt.Key_Down)
            compare(client.hits[page.selectedIndex].title, "2025 Tax Return – Café.pdf")
            keyClick(Qt.Key_Return)
            tryCompare(opened, "count", 1)
            compare(field.text, "")
        }
        function test_3_click() {
            typeQuery()
            waitForMatches()
            tryVerify(() => !!findChild(page, "resultRow-2"))
            mouseClick(findChild(page, "resultRow-2"))
            tryCompare(opened, "count", 1)
            tryVerify(() => field.activeFocus)
        }
        function test_4_missAndEscape() {
            typeQuery("nomatchxyz")
            keyClick(Qt.Key_Return)
            tryVerify(() => client.searchedText === "nomatchxyz" && !client.searching)
            compare(page.selectedIndex, -1)
            compare(page.explicitAsk, false)
            compare(client.entries.count, 0)
            keyClick(Qt.Key_Down)
            verify(page.explicitAsk)
            verify(findChild(page, "askRow").highlighted)
            keyClick(Qt.Key_Escape)
            compare(field.text, "")
            compare(opened.count, 0)
        }
        function test_5_nestedAppearance() {
            typeQuery()
            waitForMatches()
            const row = findChild(page, "resultRow-0")
            verify(row.highlighted)
            compare(page.robotStyle, "rivet")
            compare(page.accent.toString(), "#df926e")
            compare(row.background.accent, page.accent)
            const old = client.ui
            for (const style of Happy.Look.robotStyles) {
                client.ui = Object.assign({}, old, {robot_style: style.id, robot_mascot: true})
                compare(row.background.accent, page.accent)
                compare(page.robotStyle, style.id)
                verify(page.assistantIcon.endsWith(style.id === "pip" ? "happy-bot.svg" : style.id + ".svg"))
            }
            client.ui = Object.assign({}, old, {robot_mascot: false})
            verify(page.nativeLook && field.nativeLook)
            compare(row.background.accent, page.accent)
            client.ui = old
        }
        function test_copyAction() {
            typeQuery()
            waitForMatches()
            page.fileActionRequested(client.hits[0], "copy")
            verify(field.canPaste)
            compare(client.hits[0].title, "2024 Tax Return.pdf")
        }
        function test_fileMenu() {
            typeQuery()
            waitForMatches()
            keyClick(Qt.Key_F10, Qt.ShiftModifier)
            const row = findChild(page, "resultRow-0")
            const menu = findChild(row, "fileActionMenu")
            tryCompare(menu, "visible", true)
            keyClick(Qt.Key_Escape)
            tryCompare(menu, "visible", false)
            compare(field.text, "tax return")
        }
        function test_pinAndDrawer() {
            const pin = findChild(page, "windowPin")
            mouseClick(pin)
            tryCompare(page, "windowPinned", true)
            mouseClick(findChild(page, "drawerHandle"))
            tryCompare(page, "sidebarVisible", true)
            keyClick(Qt.Key_Escape)
            tryCompare(page, "sidebarVisible", false)
            verify(page.windowPinned)
            mouseClick(pin)
            compare(page.windowPinned, false)
        }
    }
}
