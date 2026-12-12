import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as Controls

Controls.Pane {
    id: notice
    property int type: MessageType.Information
    property alias text: message.text
    property bool showCloseButton: false
    readonly property color ink: type === MessageType.Error ? Theme.negativeTextColor :
        type === MessageType.Positive ? Theme.positiveTextColor :
        type === MessageType.Warning ? Theme.neutralTextColor : Theme.highlightColor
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
        Controls.ToolButton {
            visible: notice.showCloseButton
            text: qsTr("Dismiss")
            icon.name: "window-close"
            display: Controls.AbstractButton.IconOnly
            onClicked: notice.visible = false
        }
    }
}
