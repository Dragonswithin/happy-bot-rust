import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

Item {
    id: surface
    objectName: "searchResults"
    required property var session
    property bool panel: false
    signal menuClosed()
    readonly property var stateModel: session.state
    readonly property var theme: session.theme
    readonly property string problem: stateModel.notice || session.problem || stateModel.fileError || stateModel.quickError
    readonly property bool hasAsk: stateModel.active && !stateModel.recent
    readonly property bool recent: stateModel.recent && stateModel.matches.length > 0
    readonly property bool menuOpen: actions.visible
    readonly property int naturalHeight: header.height + list.contentHeight + ask.height + (panel ? theme.gap : 0)
    implicitHeight: naturalHeight
    implicitWidth: theme.unit * (session.ui.popup_width ?? 30)
    readonly property color muted: theme.readable(theme.mix(theme.text, theme.rightEdge, 0.7),
                                                  theme.rightEdge, 4.5)

    function group(hit) {
        switch (hit?.action?.type) {
        case "command": return qsTr("Do it now")
        case "launch": return qsTr("Applications")
        case "settings": return qsTr("Settings")
        default: return qsTr("Files")
        }
    }
    function showActions(hit, anchor) {
        if (hit && anchor && (hit.location || hit.action?.type === "launch")) {
            actions.hit = hit
            const point = anchor.mapToItem(surface, anchor.width, anchor.height)
            actions.popup(surface, Math.max(0, point.x - actions.width), point.y)
        }
    }
    function selectedMenu() {
        showActions(stateModel.selected, list.itemAtIndex(stateModel.selectedIndex))
    }
    // Plasma keeps keyboard focus in the bar, even for the actions menu.
    function moveMenu(step) {
        if (actions.currentIndex < 0)
            actions.currentIndex = step > 0 ? 0 : actions.count - 1
        else
            actions.currentIndex = (actions.currentIndex + actions.count + step) % actions.count
    }
    function acceptMenu() {
        const item = actions.itemAt(actions.currentIndex)
        if (item)
            item.triggered()
        actions.close()
    }
    function closeMenu() { actions.close() }
    function reveal() {
        const row = list.itemAtIndex(stateModel.selectedIndex)
        if (!row) {
            if (!stateModel.selected)
                list.contentY = 0
            return
        }
        const top = row.mapToItem(body, 0, 0).y
        if (top < list.contentY)
            list.contentY = top
        else if (top + row.height > list.contentY + list.height)
            list.contentY = top + row.height - list.height
    }
    Connections {
        target: surface.stateModel
        function onSelectedIndexChanged() { Qt.callLater(surface.reveal) }
        function onMatchesChanged() {
            actions.close()
            list.contentY = 0
            Qt.callLater(surface.reveal)
        }
    }

    SearchSurface {
        anchors.fill: parent
        visible: surface.panel
        theme: surface.theme
    }
    RowLayout {
        id: header
        visible: surface.panel
        height: visible ? Math.round(1.5 * surface.theme.unit + surface.theme.gap / 2) : 0
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.margins: surface.theme.inset
        spacing: surface.theme.gap
        SearchIcon {
            theme: surface.theme
            name: "folder-open-symbolic"
            symbolic: true
            fallback: "▤"
        }
        Controls.Label {
            Layout.fillWidth: true
            text: qsTr("Find a file")
            color: surface.theme.text
            font.weight: Font.DemiBold
            Accessible.role: Accessible.Heading
        }
    }
    Flickable {
        id: list
        objectName: "resultList"
        anchors.top: header.bottom
        anchors.bottom: ask.top
        anchors.left: parent.left
        anchors.right: parent.right
        contentWidth: width
        contentHeight: body.implicitHeight
        // A keyboard move can arrive before the delegates have been laid out.
        onContentHeightChanged: Qt.callLater(surface.reveal)
        onHeightChanged: Qt.callLater(surface.reveal)
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        Controls.ScrollBar.vertical: Controls.ScrollBar {}
        function itemAtIndex(index) {
            if (index < 0 || index >= surface.stateModel.matches.length)
                return null
            return surface.recent ? chips.itemAt(index) : rows.itemAt(index)?.row ?? null
        }

        Column {
            id: body
            width: list.width
            component SectionTitle: Controls.Label {
                property bool first: true
                width: body.width
                leftPadding: surface.theme.gap * 2
                topPadding: surface.theme.gap * (first ? 1 : 2)
                bottomPadding: surface.theme.gap
                color: surface.muted
                Accessible.role: Accessible.Heading
            }
            Controls.Label {
                id: message
                objectName: "searchMessage"
                width: body.width
                padding: surface.theme.gap * 2
                visible: !!text
                text: {
                    if (surface.problem)
                        return surface.problem
                    if (surface.stateModel.matches.length)
                        return ""
                    if (surface.stateModel.searching)
                        return qsTr("Searching…")
                    if (!surface.stateModel.recent)
                        return qsTr("Nothing on this computer matches.")
                    return surface.panel ? "" : qsTr("Type the name of an application, a setting or a file. Enter opens the top match.")
                }
                textFormat: Text.PlainText
                color: surface.problem ? surface.theme.text : surface.muted
                wrapMode: Text.Wrap
                maximumLineCount: 4
                elide: Text.ElideRight
                Accessible.role: Accessible.StaticText
            }
            SectionTitle {
                visible: surface.recent
                text: qsTr("Recent files")
            }
            Flow {
                id: flow
                visible: surface.recent
                x: surface.theme.gap
                width: body.width - 2 * x
                spacing: surface.theme.gap
                Repeater {
                    id: chips
                    model: surface.recent ? surface.stateModel.matches : []
                    delegate: ResultRow {
                        required property int index
                        required property var modelData
                        session: surface.session
                        hit: modelData
                        position: index
                        width: Math.min(flow.width, Math.ceil(implicitWidth) + surface.theme.gap)
                        chip: true
                        repeatedName: surface.stateModel.matches.filter(other => other.title === hit.title).length > 1
                        onMoreRequested: (entry, anchor) => surface.showActions(entry, anchor)
                    }
                }
            }
            Repeater {
                id: rows
                model: surface.recent ? [] : surface.stateModel.matches
                delegate: Column {
                    id: entry
                    required property var modelData
                    required property int index
                    readonly property alias row: result
                    width: body.width
                    SectionTitle {
                        objectName: "group" + entry.index
                        first: entry.index === 0
                        text: surface.group(entry.modelData)
                        visible: first || surface.group(surface.stateModel.matches[entry.index - 1]) !== text
                    }
                    ResultRow {
                        id: result
                        session: surface.session
                        position: entry.index
                        hit: entry.modelData
                        width: body.width
                        onMoreRequested: (hit, anchor) => surface.showActions(hit, anchor)
                    }
                }
            }
        }
    }

    // Keep Ask below the scrollable matches even when there is no result.
    ResultRow {
        id: ask
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.bottomMargin: surface.panel ? surface.theme.gap : 0
        panel: surface.panel
        session: surface.session
        position: surface.stateModel.matches.length
        hit: surface.stateModel.rows[position] ?? ({kind: "ask", id: "ask"})
        visible: surface.hasAsk
        height: visible ? Math.max(theme.touch, contentItem.implicitHeight) : 0
    }

    Controls.Menu {
        id: actions
        objectName: "resultActions"
        onClosed: surface.menuClosed()
        property var hit: ({})
        palette.highlight: surface.theme.focusColor
        palette.highlightedText: surface.theme.readable(surface.theme.text, surface.theme.focusColor, 4.5)
        Controls.MenuItem {
            text: qsTr("Open")
            icon.name: "document-open"
            onTriggered: surface.stateModel.choose(actions.hit.id)
        }
        Controls.MenuItem {
            text: actions.hit.location ? qsTr("Copy path") : qsTr("Copy name")
            icon.name: "edit-copy"
            onTriggered: surface.session.presentation.copyText(actions.hit.location || actions.hit.title)
        }
    }
}
