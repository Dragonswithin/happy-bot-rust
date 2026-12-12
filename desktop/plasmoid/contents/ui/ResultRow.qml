import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

Controls.ItemDelegate {
    id: row
    required property var session
    required property var hit
    required property int position
    property bool panel: false
    property bool chip: false
    property bool repeatedName: false
    signal moreRequested(var hit, Item anchor)

    readonly property var theme: session.theme
    readonly property bool ask: hit.kind === "ask"
    readonly property bool app: hit.action?.type === "launch"
    readonly property bool hasMenu: !ask && (app || !!hit.location)
    readonly property string heading: {
        if (ask)
            return (panel ? qsTr("Ask Happy Bot about “%1”") : qsTr("Ask Happy Bot to find “%1”"))
                .arg(session.state.query)
        if (repeatedName)
            return qsTr("%1 · %2").arg(hit.title).arg(detail.split("/").pop())
        return hit.title
    }
    readonly property string detail: {
        if (ask)
            return hit.subtitle ?? ""
        if (!hit.location)
            return (hit.subtitle ?? "").split(" · ").slice(1).join(" · ")
        const folder = hit.location.slice(0, hit.location.lastIndexOf("/")) || "/"
        const home = session.presentation.home
        return folder === home || folder.startsWith(home + "/") ? "~" + folder.slice(home.length) : folder
    }
    readonly property string iconName: {
        if (ask) return ""
        if (hit.kind === "folder") return "folder"
        if (hit.kind === "quick") return hit.icon || "system-run"
        return session.presentation.fileIcon(hit.title)
    }
    readonly property color tint: theme.transparent(theme.accent,
        highlighted || down ? 0.24 : hovered ? 0.12 : 0)
    readonly property color backgroundColor: Qt.tint(theme.rightEdge, tint)
    readonly property color foreground: theme.readable(theme.text, backgroundColor, 4.5)
    readonly property color secondary: theme.readable(theme.mix(foreground, backgroundColor, 0.65),
                                                      backgroundColor, 4.5)
    objectName: ask ? "askRow" : (chip ? "recentChip-" : "searchRow") + position
    height: Math.max(chip ? theme.smallIcon + theme.gap : theme.touch, contentItem.implicitHeight)
    implicitWidth: contentItem.implicitWidth
    highlighted: hit.id === session.state.selected?.id
    enabled: session.ready && !session.opening
    focusPolicy: Qt.NoFocus
    hoverEnabled: true
    padding: 0
    Accessible.name: heading
    Accessible.description: hit.location ?? detail
    Accessible.selected: highlighted
    onClicked: session.state.choose(hit.id)
    onPressAndHold: if (hasMenu) moreRequested(hit, row)
    TapHandler {
        enabled: row.hasMenu
        acceptedButtons: Qt.RightButton
        onTapped: row.moreRequested(row.hit, row)
    }
    Controls.ToolTip.visible: chip && hovered && !!detail
    Controls.ToolTip.text: detail
    Controls.ToolTip.delay: 500

    background: Rectangle {
        color: row.tint
        radius: row.theme.corner
        border.color: row.chip ? row.theme.transparent(row.theme.text, 0.2) : "transparent"
    }
    contentItem: RowLayout {
        spacing: row.chip ? row.theme.gap : 2 * row.theme.gap
        SearchIcon {
            id: icon
            theme: row.theme
            name: row.iconName
            assistant: row.ask
            fallback: row.app ? "↗" : "▤"
            Layout.preferredWidth: row.chip ? row.theme.smallIcon : row.theme.mediumIcon
            Layout.preferredHeight: Layout.preferredWidth
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            spacing: 0
            Controls.Label {
                objectName: "resultTitle"
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                text: row.heading
                textFormat: Text.PlainText
                color: row.foreground
                elide: Text.ElideRight
            }
            Controls.Label {
                objectName: "resultDetail"
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                visible: !row.chip && !!text
                text: row.detail
                textFormat: Text.PlainText
                font: row.theme.smallFont
                color: row.secondary
                elide: Text.ElideMiddle
            }
        }
        SearchButton {
            objectName: "resultMenu"
            visible: !row.chip && row.hasMenu
            theme: row.theme
            focusPolicy: Qt.NoFocus
            symbol: "overflow-menu"
            fallback: "⋮"
            text: qsTr("More actions")
            onClicked: row.moreRequested(row.hit, this)
        }
    }
}
