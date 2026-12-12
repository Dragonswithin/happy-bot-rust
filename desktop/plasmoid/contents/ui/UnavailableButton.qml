// Keep the KDE control in its place and let the parent explain why it is disabled.
import QtQuick
import QtQuick.Controls as Controls

Item {
    id: slot
    required property var theme
    required property string reason
    property alias buttonName: button.objectName
    property alias text: button.text
    property alias action: button.actionIcon
    property alias symbol: button.symbol
    property alias fallback: button.fallback
    implicitHeight: theme.touch
    implicitWidth: implicitHeight
    SearchButton {
        id: button
        anchors.fill: parent
        theme: slot.theme
        enabled: false
        Accessible.description: slot.reason
    }
    HoverHandler { id: pointer }
    Controls.ToolTip.visible: pointer.hovered
    Controls.ToolTip.delay: 500
    Controls.ToolTip.text: reason
}
