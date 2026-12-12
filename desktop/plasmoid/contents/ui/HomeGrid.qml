// Home reuses the saved tile order, sizes, greeting and input location.
// Unported actions stay disabled and never dispatch a request.
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import "homeLayout.js" as HomeLayout

Flickable {
    id: home
    objectName: "homeGrid"
    required property var session
    required property int fieldHeight
    required property int fullWidth
    readonly property var theme: session.theme
    readonly property var ui: session.ui
    readonly property alias fieldSlot: inputCard
    readonly property int gap: 2 * theme.gap
    readonly property var names: ({
        files: qsTr("Find a file"), web: qsTr("Search the web"), calculate: qsTr("Calculate"),
        help: qsTr("Desktop help"), quick: qsTr("Quick settings"), calendar: qsTr("Date and calendar"),
        system: qsTr("System info"), pictures: qsTr("Make a picture"), tasks: qsTr("Tasks"),
        fix: qsTr("Rewrite selected text"), mascot: qsTr("Happy Bot")
    })
    readonly property var keys: (ui.start_screen ?? ["files", "web", "calculate", "help", "calendar"])
        .filter(key => names[key] !== undefined)
    readonly property bool showInput: ui.start_field !== false
    readonly property var order: showInput ? ["field"].concat(keys) : keys
    readonly property int savedColumns: ui.start_grid?.[0] ?? 4
    readonly property int rows: (ui.start_grid?.[1] ?? 4) + (showInput ? 1 : 0)
    readonly property var savedPlaces: HomeLayout.place(order, ui.start_screen_places ?? {}, savedColumns, rows)
    // Square cards get shorter when the scrollbar takes room. Keep that room
    // until Home is hidden, even if the smaller cards no longer need to scroll.
    property bool keepScrollRoom: false
    readonly property bool overflowing: visible && height > 0 && contentHeight > height
    readonly property int scrollRoom: keepScrollRoom ? Math.max(theme.unit, scroll.implicitWidth) : 0
    function checkOverflow() {
        if (overflowing)
            keepScrollRoom = true
    }
    onOverflowingChanged: if (overflowing) Qt.callLater(checkOverflow)
    onVisibleChanged: if (!visible) keepScrollRoom = false
    // Use the four-column card size even when Home needs fewer columns. Base
    // its preferred width on the configuration, independent of window resizing.
    readonly property int usedColumns: Math.max(1, ...Object.values(savedPlaces).map(rect => rect[0] + rect[2]))
    readonly property real naturalWidth: savedColumns === 1 ? fullWidth
        : Math.ceil(usedColumns * (fullWidth - scrollRoom + gap) / 4 - gap + scrollRoom)
    readonly property int columns: width < Math.min(naturalWidth, 25 * theme.unit) ? 1 : savedColumns
    readonly property var places: columns === 1 ? HomeLayout.place(order, {}, 1, rows) : savedPlaces
    readonly property var field: places.field || [0, 0, columns, 1]
    readonly property bool fieldRow: columns > 1 && !!places.field && keys.every(key => {
        const rect = places[key]
        return !rect || rect[1] > field[1] || rect[1] + rect[3] <= field[1]
    })
    readonly property real usableWidth: Math.max(1, width - scrollRoom)
    readonly property real cellWidth: columns === 1 ? usableWidth
        : Math.min((usableWidth + gap) / usedColumns - gap,
                   (Math.max(fullWidth, width) - scrollRoom - 3 * gap) / 4)
    readonly property real cellHeight: columns === 1 ? Math.ceil(2 * theme.metrics.height + 2 * theme.inset) : cellWidth
    readonly property int fieldBand: fieldHeight + 2 * theme.gap
    readonly property int gridHeight: Math.ceil(Object.values(places).reduce(
        (max, rect) => Math.max(max, cellBottom(rect)), 0))
    readonly property int naturalHeight: theme.gap + greeting.height + gridHeight + theme.inset
    property date now: new Date()
    signal findFiles()
    signal appearance()

    function at(row) {
        return row * (cellHeight + gap) + (fieldRow && row > field[1] ? fieldBand - cellHeight : 0)
    }
    function cellBottom(rect) {
        return at(rect[1] + rect[3]) - gap
    }
    function showField() {
        if (!places.field)
            return
        if (inputCard.y < contentY)
            contentY = inputCard.y
        else if (inputCard.y + inputCard.height > contentY + height)
            contentY = Math.max(0, inputCard.y + inputCard.height - height)
    }
    contentWidth: width
    contentHeight: naturalHeight
    boundsBehavior: Flickable.StopAtBounds
    clip: true
    Controls.ScrollBar.vertical: Controls.ScrollBar { id: scroll }
    Timer {
        interval: 10000
        running: home.visible && home.keys.includes("calendar")
        repeat: true
        triggeredOnStart: true
        onTriggered: home.now = new Date()
    }
    RowLayout {
        id: greeting
        visible: home.ui.start_greeting !== false
        width: home.usableWidth
        y: home.theme.gap
        height: home.ui.start_greeting !== false ? Math.max(5 * home.theme.unit + home.theme.gap, implicitHeight) : 0
        spacing: home.gap
        ColumnLayout {
            Layout.fillWidth: true
            spacing: home.theme.gap
            Controls.Label {
                Layout.fillWidth: true
                text: qsTr("How can I help?")
                color: home.theme.text
                font.pointSize: Qt.application.font.pointSize * 1.65
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
            }
            Controls.Label {
                Layout.fillWidth: true
                text: qsTr("Find files, open applications or search for a setting.")
                color: home.theme.readable(home.theme.quiet, home.theme.rightEdge, 4.5)
                wrapMode: Text.Wrap
            }
        }
        Rectangle {
            Layout.rightMargin: home.theme.unit * 1.5
            Layout.preferredWidth: home.theme.unit * 4.7
            Layout.preferredHeight: Layout.preferredWidth
            radius: width / 2
            color: "transparent"
            border.color: home.theme.transparent(home.theme.accent, home.theme.nativeLook ? 0 : 0.25)
            Rectangle {
                visible: !home.theme.nativeLook
                x: parent.width * 0.15 - width / 2
                y: parent.height * 0.145 - height / 2
                width: home.theme.gap * 1.6
                height: width
                radius: width / 2
                color: home.theme.accent
            }
            SearchIcon {
                objectName: "greetingPortrait"
                anchors.centerIn: parent
                theme: home.theme
                assistant: true
                width: parent.width * (theme.nativeLook ? 0.58 : 0.8)
                height: width
            }
        }
    }

    component Card: Rectangle {
        required property var cell
        property bool selected: false
        x: cell[0] * (home.cellWidth + home.gap)
        y: greeting.y + greeting.height + home.at(cell[1])
        width: cell[2] * (home.cellWidth + home.gap) - home.gap
        height: home.cellBottom(cell) - home.at(cell[1])
        radius: home.theme.corner * 2
        border.color: selected ? home.theme.focusColor : home.theme.transparent(home.theme.text, 0.16)
        border.width: selected ? 2 : 1
        color: selected ? home.theme.transparent(home.theme.accent, 0.21) : home.theme.transparent(home.theme.text, 0.04)
    }
    Card {
        id: inputCard
        objectName: "homeFieldCard"
        cell: home.field
        // Keep the actual input focused for typing and paste when Home has
        // its field tucked away. It moves to the finder on the first edit.
        height: home.places.field ? home.cellBottom(cell) - home.at(cell[1]) : 0
        clip: !home.places.field
    }
    Repeater {
        model: home.keys.filter(key => !!home.places[key])
        delegate: Card {
            id: card
            required property string modelData
            cell: home.places[modelData] ?? [0, 0, 1, 1]
            selected: tile.visualFocus || (tile.hovered && tile.enabled)
            Controls.AbstractButton {
                id: tile
                objectName: "tile-" + card.modelData
                anchors.fill: parent
                text: home.names[card.modelData]
                enabled: card.modelData === "files" || card.modelData === "quick"
                Accessible.description: enabled ? "" : qsTr("Unavailable in the search preview")
                hoverEnabled: true
                onClicked: card.modelData === "files" ? home.findFiles() : home.appearance()
                contentItem: Item {
                    opacity: tile.enabled || ["calendar", "mascot"].includes(card.modelData) ? 1 : 0.55
                    GridLayout {
                        anchors.centerIn: parent
                        width: parent.width - home.gap
                        columns: home.columns === 1 ? 2 : 1
                        rowSpacing: home.theme.gap
                        columnSpacing: home.gap
                        SearchIcon {
                            theme: home.theme
                            action: card.modelData === "mascot" ? "" : card.modelData
                            assistant: card.modelData === "mascot"
                            symbolic: true
                            fallback: tile.text.charAt(0)
                            Layout.alignment: Qt.AlignHCenter
                            Layout.preferredWidth: home.columns === 1 ? home.theme.smallIcon * 1.25 : home.theme.mediumIcon
                            Layout.preferredHeight: Layout.preferredWidth
                        }
                        Controls.Label {
                            Layout.fillWidth: true
                            visible: card.modelData !== "mascot"
                            horizontalAlignment: home.columns === 1 ? Text.AlignLeft : Text.AlignHCenter
                            text: card.modelData === "calendar"
                                ? home.now.toLocaleTimeString(Qt.locale(), Locale.ShortFormat) + "\n" + Qt.formatDate(home.now, "ddd d MMM")
                                : tile.text
                            color: home.theme.text
                            wrapMode: Text.Wrap
                            maximumLineCount: 2
                            elide: Text.ElideRight
                        }
                    }
                }
            }
            HoverHandler { id: pointer }
            Controls.ToolTip.visible: pointer.hovered && !tile.enabled && card.modelData !== "mascot"
            Controls.ToolTip.text: qsTr("%1 is unavailable in the search preview.").arg(tile.text)
            Controls.ToolTip.delay: 500
        }
    }
}
