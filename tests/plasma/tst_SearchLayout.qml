// Exercise the panel field and results with mascot and Native looks: artwork,
// live accent, padding, result rows, long drafts and the keyboard action menu.
import QtQuick
import QtQuick.Layouts
import QtTest
import org.kde.kirigami as Kirigami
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
            results.mainItem.parent = fixture
            results.mainItem.x = fixture.width / 2
            results.mainItem.y = bar.height
        }
        function test_artworkAndLiveAccent() {
            fixture.useNative = false
            for (const mascot of Rewrite.Look.robotStyles) {
                fixture.style = mascot.id
                compare(robot.design.id, mascot.id)
                compare(bar.accent, Rewrite.Look.robotDesign(mascot.id).accent)
                compare(String(robot.artwork).split("/images/").pop(),
                        String(Rewrite.Look.robotImage(mascot.id)).split("/images/").pop())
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
                compare(bar.nativeLook, useNative)
                verify(bar.width > 0 && bar.height > 0)
                compare(input.leftPadding, bar.buttonWidth)
                verify(input.placeholderText.length > 0)
                if (!useNative)
                    compare(bar.accent, Rewrite.Look.robotDesign(fixture.style).accent)
                verify(results.mainItem.width >= Kirigami.Units.gridUnit * 30 - 1)
                verify(results.mainItem.height > 0)
                const row = findChild(results.mainItem, "resultRow-0")
                const next = findChild(results.mainItem, "resultRow-1")
                verify(row && next)
                verify(Rewrite.Look.hitWhere(fixture.hits[0]).length > 0)
                verify(String(Rewrite.Look.hitIcon(fixture.hits[0])).length > 0)
                verify(row.height > 0)
                compare(next.height, row.height)
                const top = row.mapToItem(results.mainItem, 0, 0).y
                verify(top >= 0 && top + row.height <= results.mainItem.height)
                verify(next.mapToItem(results.mainItem, 0, 0).y >= top + row.height)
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
