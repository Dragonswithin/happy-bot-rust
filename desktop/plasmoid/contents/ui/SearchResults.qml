import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

Rectangle {
    id: surface
    objectName: "searchResults"
    required property var session
    property bool panel: false
    readonly property var stateModel: session.state
    readonly property var theme: session.theme
    readonly property int rowHeight: Math.max(56, Math.ceil(metrics.height * 2 + 18))
    readonly property int naturalHeight: 28 + heading.implicitHeight
        + (message.visible ? message.implicitHeight + 8 : 0)
        + Math.max(1, stateModel.rows.length) * rowHeight
    readonly property string problem: stateModel.notice || session.problem || stateModel.fileError || stateModel.quickError
    color: theme.base
    border.width: 1
    border.color: theme.rule
    radius: theme.nativeLook ? 4 : 12
    implicitHeight: naturalHeight
    implicitWidth: 440
    FontMetrics { id: metrics; font: heading.font }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 9
        spacing: 5
        Controls.Label {
            id: heading
            Layout.fillWidth: true
            Layout.leftMargin: 7
            Layout.rightMargin: 7
            text: {
                if (surface.session.recovery)
                    return qsTr("Settings need attention")
                if (surface.session.opening)
                    return qsTr("Opening…")
                if (surface.stateModel.searching)
                    return qsTr("Searching…")
                if (surface.stateModel.recent)
                    return surface.stateModel.matches.length ? qsTr("Recently opened") : qsTr("Find a file")
                if (surface.stateModel.matches.length === 0)
                    return surface.problem.length ? qsTr("Search") : qsTr("No matches")
                return surface.stateModel.matches.length === 1 ? qsTr("1 match") : qsTr("%1 matches").arg(surface.stateModel.matches.length)
            }
            font.weight: Font.DemiBold
            color: surface.theme.readable(surface.theme.quiet, surface.color, 4.5)
        }
        Controls.Label {
            id: message
            objectName: "searchMessage"
            Layout.fillWidth: true
            Layout.leftMargin: 7
            Layout.rightMargin: 7
            visible: text.length > 0
            text: surface.problem
            textFormat: Text.PlainText
            color: surface.theme.ink
            wrapMode: Text.Wrap
            maximumLineCount: 4
            elide: Text.ElideRight
            Accessible.role: Accessible.StaticText
        }
        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Controls.Label {
                anchors.centerIn: parent
                width: parent.width - 24
                wrapMode: Text.Wrap
                horizontalAlignment: Text.AlignHCenter
                visible: !surface.stateModel.rows.length && !surface.problem && !surface.stateModel.searching
                text: qsTr("Type part of a filename to see matches here.")
                color: surface.theme.readable(surface.theme.quiet, surface.color, 4.5)
            }
            ListView {
                id: results
                objectName: "resultList"
                anchors.fill: parent
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                keyNavigationEnabled: false
                model: surface.stateModel.rows
                currentIndex: surface.stateModel.selectedIndex
                onCurrentIndexChanged: {
                    if (currentIndex >= 0)
                        positionViewAtIndex(currentIndex, ListView.Contain)
                }
                Controls.ScrollBar.vertical: Controls.ScrollBar {}
                delegate: Controls.ItemDelegate {
                    id: row
                    required property var modelData
                    required property int index
                    objectName: "searchRow" + index
                    width: results.width
                    height: surface.rowHeight
                    highlighted: index === results.currentIndex
                    enabled: surface.session.ready && !surface.session.opening
                    focusPolicy: Qt.NoFocus
                    hoverEnabled: true
                    padding: 10
                    readonly property color backgroundColor: highlighted ? surface.theme.selected
                        : hovered ? surface.theme.mix(surface.theme.accent, surface.color, 0.13) : surface.color
                    readonly property color foreground: highlighted ? surface.theme.selectedText : surface.theme.ink
                    Accessible.name: modelData.title
                    Accessible.description: modelData.location ?? modelData.subtitle ?? ""
                    Accessible.selected: highlighted
                    onClicked: surface.stateModel.choose(modelData.id)
                    background: Rectangle {
                        color: row.backgroundColor
                        radius: surface.theme.nativeLook ? 3 : 8
                        border.width: row.highlighted && !surface.theme.nativeLook ? 1 : 0
                        border.color: surface.theme.focusColor
                    }
                    contentItem: RowLayout {
                        spacing: 12
                        Controls.Label {
                            Layout.preferredWidth: 40
                            horizontalAlignment: Text.AlignHCenter
                            text: {
                                const item = row.modelData
                                if (item.kind === "folder") return qsTr("Folder")
                                if (item.kind === "ask") return "?"
                                if (item.kind === "quick")
                                    return item.action.type === "launch" ? qsTr("App") : "↗"
                                const ext = item.location.split("/").pop().split(".")
                                return ext.length > 1 && ext[ext.length - 1].length <= 4 ? ext[ext.length - 1].toUpperCase() : qsTr("File")
                            }
                            textFormat: Text.PlainText
                            font.weight: Font.DemiBold
                            font.pointSize: Qt.application.font.pointSize - 1
                            color: row.foreground
                            elide: Text.ElideRight
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 2
                            Controls.Label {
                                Layout.fillWidth: true
                                text: row.modelData.title
                                textFormat: Text.PlainText
                                font.weight: Font.DemiBold
                                color: row.foreground
                                elide: Text.ElideMiddle
                            }
                            Controls.Label {
                                Layout.fillWidth: true
                                text: row.modelData.location ?? row.modelData.subtitle ?? ""
                                textFormat: Text.PlainText
                                color: surface.theme.readable(surface.theme.mix(row.foreground, row.backgroundColor, 0.75), row.backgroundColor, 4.5)
                                elide: Text.ElideMiddle
                            }
                        }
                        Controls.Label {
                            visible: row.highlighted
                            text: "↵"
                            color: row.foreground
                            font.pointSize: Qt.application.font.pointSize + 3
                        }
                    }
                }
            }
        }
    }
}
