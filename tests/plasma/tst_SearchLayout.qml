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
        (title, n) => ({kind: "file", title: title, location: Rewrite.Look.homePath + "/Finance/" + title, id: String(n)}))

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
    Rewrite.AssistantSession {
        id: client
        autoConnect: false
        ui: fixture.prefs
        fileHits: fixture.hits
        searchedText: "tax"
    }
    Rewrite.PanelBar {
        id: bar
        x: fixture.width / 2
        width: Layout.preferredWidth
        height: Kirigami.Units.gridUnit * 2
        iconName: Rewrite.Look.assistantIcon(!fixture.useNative, fixture.style)
        nativeLook: fixture.useNative
        accent: results.mainItem.accent
        onActionsRequested: results.openSelectedMenu()
        onSelectionMove: delta => picker.move(delta)
    }
    Rewrite.SearchSelection {
        id: picker
        session: client
        query: bar.text
    }
    Rewrite.PanelResults {
        id: results
        session: client
        query: "tax"
        selectedIndex: picker.index
        minimumWidthInGridUnits: 30
        maximumHeightInGridUnits: 26
        assistantIcon: bar.iconName
        useRobotMascot: !fixture.useNative
    }
    Rewrite.RobotCharacter {
        id: robot
        width: 16
        height: width
        robotStyle: fixture.style
        animate: false
    }

    TestCase {
        name: "KDELayout"
        when: windowShown
        readonly property var input: findChild(bar, "panelSearch")
        function initTestCase() {
            oldResults.mainItem.parent = fixture
            oldResults.mainItem.y = oldBar.height
            results.mainItem.parent = fixture
            results.mainItem.x = fixture.width / 2
            results.mainItem.y = bar.height
        }
        function test_artworkAndLiveAccent() {
            fixture.useNative = false
            for (const mascot of Original.Look.robotStyles) {
                fixture.style = mascot.id
                compare(robot.design.id, mascot.id)
                compare(bar.accent, Original.Look.robotDesign(mascot.id).accent)
                compare(String(robot.artwork).split("/images/").pop(),
                        String(Original.Look.robotImage(mascot.id)).split("/images/").pop())
            }
        }
        function test_panelDraftLength() {
            const draft = "🦀".repeat(19999) + "end"
            bar.setText(draft)
            verify(input.text === draft)
            bar.setText("")
        }
        function test_panelGeometry() {
            fixture.style = "rivet"
            for (const useNative of [false, true, false]) {
                fixture.useNative = useNative
                verify(waitForRendering(bar))
                compare(bar.width, oldBar.width)
                compare(bar.height, oldBar.height)
                compare(input.leftPadding, oldBar.buttonWidth)
                const originalField = Array.from(oldBar.children).find(child => child.placeholderText !== undefined)
                verify(!!originalField)
                compare(input.placeholderText, originalField.placeholderText)
                compare(bar.nativeLook, oldBar.nativeLook)
                compare(bar.accent, oldBar.accent)
                compare(results.mainItem.width, oldResults.mainItem.width)
                const oldRow = findChild(oldResults.mainItem, "resultRow-0")
                const row = findChild(results.mainItem, "resultRow-0")
                verify(oldRow && row)
                compare(Rewrite.Look.hitWhere(fixture.hits[0]), Original.Look.hitWhere(fixture.hits[0]))
                compare(Rewrite.Look.hitIcon(fixture.hits[0]), Original.Look.hitIcon(fixture.hits[0]))
                compare(row.height, oldRow.height)
                compare(row.mapToItem(results.mainItem, 0, 0).y, oldRow.mapToItem(oldResults.mainItem, 0, 0).y)
                compare(results.mainItem.height, oldResults.mainItem.height)
                compare(row.background.color, oldRow.background.color)
            }
        }
        function test_panelMenuKeepsQuery() {
            bar.setText("tax")
            bar.takeFocus()
            keyClick(Qt.Key_F10, Qt.ShiftModifier)
            const row = findChild(results.mainItem, "resultRow-0")
            const menu = findChild(row, "fileActionMenu")
            tryCompare(menu, "opened", true)
            keyClick(Qt.Key_Down)
            verify(menu.currentIndex >= 0)
            compare(results.selectedIndex, 0)
            keyClick(Qt.Key_Escape)
            tryCompare(menu, "visible", false)
            compare(input.text, "tax")
            input.forceActiveFocus()
            keyClick(Qt.Key_Down)
            compare(results.selectedIndex, 1)
        }
    }
}
