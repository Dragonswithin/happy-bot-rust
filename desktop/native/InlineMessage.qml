import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as Controls
import ".." as Happy

Controls.Pane {
    id: notice
    property int type: MessageType.Information
    property alias text: message.text
    property bool showCloseButton: false
    readonly property var appearance: Happy.Look.controlTheme(parent, Theme.highlightColor)
    readonly property color ink: type === MessageType.Error ? Theme.negativeTextColor :
        type === MessageType.Positive ? Theme.positiveTextColor :
        type === MessageType.Warning ? Theme.neutralTextColor : appearance.accent
    padding: Units.largeSpacing
    background: Rectangle {
        color: Theme.alpha(notice.ink, 0.1)
        border.color: Theme.alpha(notice.ink, 0.52)
        radius: Units.cornerRadius
    }
    contentItem: RowLayout {
        Controls.Label {
            id: message
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
        }
        Happy.ThemedControls.ToolButton {
            objectName: "portableDismissMessage"
            visible: notice.showCloseButton
            text: qsTr("Dismiss")
            icon.name: "window-close"
            display: Controls.AbstractButton.IconOnly
            onClicked: notice.visible = false
        }
    }
}
