import QtQuick
import QtQuick.Controls as Controls

Controls.TextField {
    id: field
    selectByMouse: true
    echoMode: reveal.checked ? TextInput.Normal : TextInput.Password
    implicitHeight: Math.max(Units.gridUnit * 2, contentHeight + topPadding + bottomPadding)
    rightPadding: reveal.width + Units.smallSpacing
    onVisibleChanged: if (!visible) reveal.checked = false
    Controls.ToolButton {
        id: reveal
        anchors.right: parent.right
        height: parent.height
        width: height
        checkable: true
        text: checked ? qsTr("Hide password") : qsTr("Show password")
        icon.name: checked ? "visibility-off" : "visibility"
        display: Controls.AbstractButton.IconOnly
    }
}
