import QtQuick
import QtQuick.Controls as Controls

Controls.TextField {
    id: field
    property var rightActions: ["clear"]
    property bool showClearButton: rightActions.length > 0
    selectByMouse: true
    implicitHeight: Math.max(Units.gridUnit * 2, contentHeight + topPadding + bottomPadding)
    leftPadding: background?.margins?.left ?? Units.largeSpacing
    rightPadding: background?.margins?.right ?? (clear.visible ? clear.width : Units.largeSpacing)
    Controls.ToolButton {
        id: clear
        width: height
        height: parent.height
        anchors.right: parent.right
        display: Controls.AbstractButton.IconOnly
        visible: field.showClearButton && !!field.text
        text: qsTr("Clear")
        icon.name: "edit-clear"
        onClicked: { field.clear(); field.forceActiveFocus() }
    }
}
