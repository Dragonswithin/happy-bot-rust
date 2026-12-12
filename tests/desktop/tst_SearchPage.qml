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
    TextInput { id: clipboardCheck; visible: false }

    TestCase {
        name: "SharedSearchPage"
        when: windowShown
        SignalSpy { id: opened; target: client; signalName: "opened" }

        function init() {
            tryCompare(client, "ready", true)
            page.back()
            page.takeFocus()
            tryVerify(() => page.bar.input.activeFocus)
            opened.clear()
        }
        function cleanup() {
            page.pinnable = false
            page.pinned = false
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
            for (const name of ["mascotChoice", "useSavedStyle", "finishAppearance"]) {
                const control = findChild(dialog.contentItem, name)
                verify(control.visible)
                // Some Qt styles paint the caption entirely in the background.
                verify([control.background, control.contentItem].some(
                    item => item && item.visible && item.opacity > 0), name)
            }
            compare(row.backgroundColor, theme.mix(theme.palette.highlight, theme.surface, 0.24))
            verify(theme.contrast(row.foreground, row.backgroundColor) >= 4.5)
            keyClick(Qt.Key_Space)
            verify(choice.enabled)
            keyClick(Qt.Key_Tab)
            tryCompare(choice, "activeFocus", true)
            keyClick(Qt.Key_Down)
            tryCompare(theme, "style", "orbit")
            compare(row.backgroundColor, theme.mix(theme.accent, theme.rightEdge, 0.24))
            verify(theme.contrast(row.foreground, row.backgroundColor) >= 4.5)
            verify(theme.contrast(row.secondary, row.backgroundColor) >= 4.5)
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
        function test_6_homeAndFinder() {
            verify(page.homeVisible)
            for (const name of ["drawerHandle", "attachFiles"]) {
                const button = findChild(page, name)
                verify(button.visible && !button.enabled, name)
                verify(button.Accessible.description.includes("unavailable"))
            }
            const portrait = findChild(page, "greetingPortrait")
            tryCompare(portrait, "loaded", true)
            verify(portrait.robot)
            for (const style of Object.keys(client.theme.accents)) {
                client.theme.preview = style
                tryCompare(portrait, "loaded", true)
                verify(client.theme.artwork.toString().endsWith(
                       style === "pip" ? "/happy-bot.svg" : "/robots/" + style + ".svg"))
            }
            client.theme.preview = "native"
            verify(!portrait.robot)
            compare(portrait.iconName, "tools-wizard")
            verify(!findChild(page, "tile-web").enabled)
            mouseClick(findChild(page, "tile-files"))
            tryCompare(page, "homeVisible", false)
            tryCompare(page.bar.input, "activeFocus", true)
            compare(findChild(page, "viewHeading").text, "Find a file")
            verify(!findChild(page, "drawerHandle").visible && !findChild(page, "attachFiles").visible)
            compare(page.bar.input.placeholderText, "Type an app or file name…")
            typeQuery()
            waitForMatches()
            const list = findChild(page, "resultList")
            compare(findChild(list, "group0").text, "Files")
            compare(list.itemAtIndex(0).detail, "~/Documents/Finance")
            verify(findChild(page, "askRow").heading.includes("tax return"))
            mouseClick(findChild(page, "assistantBack"))
            tryCompare(page, "homeVisible", true)
            tryCompare(page.bar.input, "activeFocus", true)
            compare(page.bar.text, "")
            compare(opened.count, 0)
        }
        function test_7_resultMenu() {
            typeQuery()
            waitForMatches()
            const list = findChild(page, "resultList")
            const menu = findChild(page, "resultActions")
            keyClick(Qt.Key_Down)
            keyClick(Qt.Key_F10, Qt.ShiftModifier)
            tryCompare(menu, "opened", true)
            compare(menu.hit.id, client.state.selected.id)
            keyClick(Qt.Key_Escape)
            tryCompare(menu, "visible", false)
            tryCompare(page.bar.input, "activeFocus", true)
            mouseClick(findChild(list.itemAtIndex(2), "resultMenu"))
            tryCompare(menu, "opened", true)
            compare(menu.hit.id, client.state.files[2].id)
            mouseClick(menu.itemAt(1))
            tryCompare(menu, "visible", false)
            tryCompare(page.bar.input, "activeFocus", true)
            clipboardCheck.paste()
            compare(clipboardCheck.text, client.state.files[2].location)
            compare(opened.count, 0)
        }
        function test_8_pinnedAndDisabled() {
            tryCompare(client.state, "searching", false)
            tryCompare(client, "checking", false)
            page.pinnable = true
            verify(!findChild(page, "appearanceButton").visible)
            const pin = findChild(page, "windowPin")
            mouseClick(pin)
            verify(pin.checked && page.pinned)
            client.theme.preview = "native"
            verify(pin.checked && page.pinned)
            mouseClick(pin)
            verify(!pin.checked && !page.pinned)
            const send = findChild(page, "openSelection")
            verify(!send.enabled)
            mouseClick(send)
            compare(opened.count, 0)
        }
    }
}
