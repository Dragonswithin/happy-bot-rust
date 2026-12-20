import QtQuick
import QtQuick.Controls as Controls

ThemedControls.Field {
    id: field
    echoMode: reveal.checked ? TextInput.Normal : TextInput.Password
    rightPadding: reveal.width + Units.smallSpacing
    onVisibleChanged: if (!visible) reveal.checked = false
    ThemedControls.Action {
        id: reveal
        objectName: "portableRevealPassword"
        anchors.right: parent.right
        height: parent.height
        width: height
        checkable: true
        text: checked ? qsTr("Hide password") : qsTr("Show password")
        icon.name: checked ? "visibility-off" : "visibility"
        display: Controls.AbstractButton.IconOnly
    }
}
