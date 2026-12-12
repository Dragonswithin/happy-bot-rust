import QtQuick
import QtQuick.Controls as Controls

Controls.ToolButton {
    id: button
    required property var theme
    property string symbol: ""
    property string actionIcon: ""
    property string fallback: ""
    property bool showLabel: false
    readonly property bool emphasized: activeFocus || down || checked
    implicitWidth: showLabel ? Math.ceil(contentItem.implicitWidth + theme.gap * 2.5) : theme.touch
    implicitHeight: theme.touch
    padding: 0
    hoverEnabled: true
    focusPolicy: Qt.TabFocus
    Accessible.name: text
    Controls.ToolTip.visible: (hovered || visualFocus) && !showLabel
    Controls.ToolTip.text: text
    Controls.ToolTip.delay: 550

    background: Rectangle {
        radius: button.theme.corner * (button.theme.nativeLook ? 1 : 2)
        color: button.theme.nativeLook && !button.hovered && !button.emphasized ? "transparent"
            : button.theme.mix(button.theme.accent, button.theme.surface, button.hovered || button.emphasized ? 0.24 : 0.13)
        border.width: button.emphasized ? 2 : 1
        border.color: button.emphasized ? button.theme.focusColor : button.theme.nativeLook
            ? "transparent" : button.theme.transparent(button.theme.accent, 0.38)
        opacity: button.enabled ? 1 : 0.55
    }
    contentItem: Item {
        implicitWidth: group.implicitWidth
        implicitHeight: group.implicitHeight
        opacity: button.enabled ? 1 : 0.48
        Row {
            id: group
            anchors.centerIn: parent
            spacing: button.theme.gap
            SearchIcon {
                theme: button.theme
                name: button.symbol
                action: button.actionIcon
                symbolic: true
                fallback: button.fallback
                width: Math.round(button.theme.smallIcon * 1.25)
                height: width
                anchors.verticalCenter: parent.verticalCenter
            }
            Text {
                visible: button.showLabel
                anchors.verticalCenter: parent.verticalCenter
                text: button.text
                font: button.font
                color: button.theme.text
                textFormat: Text.PlainText
            }
        }
    }
}
