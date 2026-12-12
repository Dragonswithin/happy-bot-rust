// Exercise the actual KDE components and the port with identical results.
import QtQuick
import QtQuick.Layouts
import QtTest
import org.kde.kirigami as Kirigami
import "../contents/ui" as Original
import "../rust/ui" as Rewrite

Item {
    id: fixture
    width: 1200
    height: 680

    function i18n(message, a, b) { return message.replace("%1", a).replace("%2", b) }
    function i18np(one, many, n) { return i18n(n === 1 ? one : many, n) }
    function i18nc(context, message) { return message }
    property bool useNative: false
    property string style: "rivet"
    readonly property var prefs: ({ robot_mascot: !useNative, robot_style: style, popup_width: 30, popup_height: 26 })
    readonly property var hits: ["Tax return.pdf", "Tax return – Café.pdf", "Tax notes.txt"].map(
        (title, n) => ({kind: "file", title: title, location: client.presentation.home + "/Finance/" + title, id: String(n)}))

    Original.AssistantSession {
        id: reference
        configuredUrl: "http://127.0.0.1:9"
        ui: fixture.prefs
        fileHits: fixture.hits
        searchedText: "tax"
    }
    Original.PanelBar {
        id: oldBar
        width: Layout.preferredWidth
        height: Kirigami.Units.gridUnit * 2
        iconName: Original.Look.assistantIcon(!fixture.useNative, fixture.style)
        nativeLook: fixture.useNative
        accent: oldResults.mainItem.accent
    }
    Original.PanelResults {
        id: oldResults
        session: reference
        query: "tax"
        selectedIndex: 0
        minimumWidthInGridUnits: 30
        maximumHeightInGridUnits: 26
        assistantIcon: oldBar.iconName
        useRobotMascot: !fixture.useNative
    }
    Rewrite.SearchSession {
        id: client
        enabled: false
        health: ({status: "idle", ui: fixture.prefs})
        theme.unit: Kirigami.Units.gridUnit
        theme.gap: Kirigami.Units.smallSpacing
        theme.corner: Kirigami.Units.cornerRadius
        theme.smallFont: Kirigami.Theme.smallFont
    }
    Rewrite.SearchField {
        id: bar
        x: fixture.width / 2
        session: client
        inPanel: true
        panelResults: results
        onMenuRequested: results.selectedMenu()
    }
    Rewrite.SearchResults {
        id: results
        x: fixture.width / 2
        y: bar.height
        session: client
        panel: true
    }
    Rewrite.PanelMascot {
        id: robot
        width: 16
        height: width
        theme: client.theme
        animate: false
    }

    TestCase {
        name: "KDELayout"
        when: windowShown
        function initTestCase() {
            oldResults.mainItem.parent = fixture
            oldResults.mainItem.y = oldBar.height
            client.state.reset("tax", true)
            client.state.receive(client.state.revision, true, fixture.hits, "")
            client.state.receive(client.state.revision, false, [], "")
        }
        function test_artworkAndLiveAccent() {
            for (const style of Object.keys(client.theme.accents)) {
                fixture.style = style
                compare(robot.design.id, style)
                compare(client.theme.accent, Original.Look.robotDesign(style).accent)
                compare(String(client.theme.artwork).split("/images/").pop(),
                        String(Original.Look.robotImage(style)).split("/images/").pop())
            }
        }
        function test_panelGeometry() {
            fixture.style = "rivet"
            for (const useNative of [false, true, false]) {
                fixture.useNative = useNative
                verify(waitForRendering(results))
                compare(bar.width, oldBar.width)
                compare(bar.height, oldBar.height)
                compare(bar.input.leftPadding, oldBar.buttonWidth)
                const originalField = Array.from(oldBar.children).find(child => child.placeholderText !== undefined)
                verify(!!originalField)
                compare(bar.input.placeholderText, originalField.placeholderText)
                compare(client.theme.nativeLook, oldBar.nativeLook)
                if (!useNative) compare(client.theme.accent, oldBar.accent)
                compare(results.width, oldResults.mainItem.width)
                const oldRow = findChild(oldResults.mainItem, "resultRow-0")
                const row = findChild(results, "searchRow0")
                verify(oldRow !== null && row !== null)
                compare(row.detail, Original.Look.hitWhere(fixture.hits[0]))
                compare(row.iconName, Original.Look.hitIcon(fixture.hits[0]))
                compare(row.height, oldRow.height)
                const y = row.mapToItem(results, 0, 0).y
                const oldY = oldRow.mapToItem(oldResults.mainItem, 0, 0).y
                // Different Qt styles round the small group heading differently.
                verify(Math.abs(y - oldY) <= 3, "First match offset " + y + " / " + oldY)
                verify(Math.abs(results.height - oldResults.mainItem.height) <= 3,
                       "Popup height " + results.height + " / " + oldResults.mainItem.height)
                verify(client.theme.contrast(row.foreground, row.backgroundColor) >= 4.5)
            }
        }
        function test_panelMenuKeepsQuery() {
            bar.input.text = "tax"
            bar.takeFocus()
            keyClick(Qt.Key_F10, Qt.ShiftModifier)
            const menu = findChild(results, "resultActions")
            tryCompare(menu, "opened", true)
            // The real results window never takes focus from the panel.
            bar.input.forceActiveFocus()
            tryCompare(bar.input, "activeFocus", true)
            verify(menu.visible)
            keyClick(Qt.Key_Down)
            verify(menu.currentIndex >= 0)
            compare(client.state.selectedIndex, 0)
            keyClick(Qt.Key_Escape)
            tryCompare(menu, "visible", false)
            compare(bar.input.text, "tax")
            compare(client.state.query, "tax")
            keyClick(Qt.Key_Down)
            compare(client.state.selectedIndex, 1)
        }
    }
}
