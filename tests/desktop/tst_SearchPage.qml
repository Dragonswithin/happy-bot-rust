import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 690
    height: 500

    Happy.SearchSession { id: client }
    Happy.SearchPage {
        id: page
        anchors.fill: parent
        session: client
    }

    TestCase {
        name: "SharedSearchPage"
        when: windowShown
        SignalSpy { id: opened; target: client; signalName: "opened" }

        function init() {
            tryCompare(client, "ready", true)
            page.bar.clear()
            page.takeFocus()
            tryVerify(() => page.bar.input.activeFocus)
            opened.clear()
        }
        function cleanup() {
            if (page.options.visible)
                page.options.close()
            client.theme.preview = ""
        }
        function typeQuery() {
            for (const c of "tax return")
                keyClick(c)
        }
        function waitForMatches() {
            tryCompare(client.state, "searching", false)
            compare(client.state.fileError, "")
            compare(client.state.files.length, 3)
            compare(client.state.selectedIndex, 0)
            verify(page.bar.input.activeFocus)
        }
        function test_1_fastEnter() {
            typeQuery()
            keyClick(Qt.Key_Return)
            tryCompare(opened, "count", 1)
            compare(page.bar.text, "")
            verify(page.bar.input.activeFocus)
            page.takeFocus()
            tryCompare(client.state, "searching", false)
            compare(client.state.matches[0].title, "2024 Tax Return.pdf")
            compare(client.state.selectedIndex, -1)
        }
        function test_2_keyboard() {
            typeQuery()
            waitForMatches()
            keyClick(Qt.Key_Down)
            compare(client.state.selected.title, "2025 Tax Return – Café.pdf")
            keyClick(Qt.Key_Return)
            tryCompare(opened, "count", 1)
            compare(page.bar.text, "")
        }
        function test_3_click() {
            typeQuery()
            waitForMatches()
            const list = findChild(page, "resultList")
            tryVerify(() => list.itemAtIndex(2) !== null)
            mouseClick(list.itemAtIndex(2))
            tryCompare(opened, "count", 1)
            verify(page.bar.input.activeFocus)
        }
        function test_4_missAndEscape() {
            for (const c of "nomatchxyz")
                keyClick(c)
            keyClick(Qt.Key_Return)
            tryCompare(client.state, "searching", false)
            compare(client.state.selectedIndex, -1)
            compare(client.state.notice, "")
            keyClick(Qt.Key_Down)
            keyClick(Qt.Key_Return)
            verify(client.state.notice.includes("No message"))
            keyClick(Qt.Key_Escape)
            compare(page.bar.text, "")
            compare(client.state.active, false)
            compare(opened.count, 0)
        }
        function test_5_nestedAppearance() {
            typeQuery()
            waitForMatches()
            const theme = client.theme
            compare(theme.style, "rivet")
            compare(theme.accent.toString(), "#df926e")
            const row = findChild(page, "resultList").itemAtIndex(0)
            verify(row.highlighted)
            keyClick(Qt.Key_Comma, Qt.ControlModifier)
            const dialog = page.options
            tryCompare(dialog, "opened", true)
            const nativeSwitch = findChild(dialog.contentItem, "nativeSwitch")
            const choice = findChild(dialog.contentItem, "mascotChoice")
            verify(nativeSwitch.activeFocus)
            verify(!nativeSwitch.checked && choice.enabled)
            compare(choice.currentText, "Rivet")
            keyClick(Qt.Key_Space)
            verify(nativeSwitch.checked && !choice.enabled)
            verify(theme.nativeLook)
            compare(row.backgroundColor, theme.palette.highlight)
            verify(theme.contrast(row.foreground, row.backgroundColor) >= 4.5)
            keyClick(Qt.Key_Space)
            verify(choice.enabled)
            keyClick(Qt.Key_Tab)
            tryCompare(choice, "activeFocus", true)
            keyClick(Qt.Key_Down)
            tryCompare(theme, "style", "orbit")
            compare(row.backgroundColor, theme.selected)
            compare(dialog.palette.highlight, theme.focusColor)
            keyClick(Qt.Key_Space)
            tryCompare(choice.popup, "opened", true)
            const list = choice.popup.contentItem
            tryVerify(() => list.itemAtIndex(choice.highlightedIndex) !== null)
            const option = list.itemAtIndex(choice.highlightedIndex)
            verify(option.highlighted)
            compare(option.background.color, theme.selected)
            theme.preview = "rivet"
            compare(option.background.color, theme.selected)
            compare(option.background.border.color, theme.focusColor)
            keyClick(Qt.Key_Escape)
            tryCompare(choice.popup, "visible", false)
            verify(dialog.visible)
            for (const style of Object.keys(theme.accents)) {
                theme.preview = style
                verify(theme.contrast(theme.focusColor, theme.base) >= 3)
                verify(theme.contrast(theme.selectedText, theme.selected) >= 4.5)
                verify(theme.contrast(theme.badgeText, theme.badge) >= 4.5)
            }
            keyClick(Qt.Key_Escape)
            tryCompare(dialog, "visible", false)
            tryCompare(page.bar.input, "activeFocus", true)
            compare(page.bar.text, "tax return")
            compare(opened.count, 0)
        }
    }
}
