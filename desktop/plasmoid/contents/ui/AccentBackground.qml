// Some desktop styles ignore the palette highlight on buttons and pickers.
// Restore their own backgrounds in Native mode, including disabled states.
import QtQuick

Rectangle {
    required property var theme
    readonly property var control: parent
    property bool primary: false
    property bool flat: false
    property bool drawLabel: true
    property bool picker: false
    readonly property bool emphasized: control.down || control.hovered || primary
    readonly property bool focused: control.activeFocus && control.enabled

    anchors.fill: parent
    z: -1
    visible: !theme.nativeLook
    radius: 7
    color: flat && !emphasized ? "transparent" : theme.mix(theme.accent, theme.base,
        control.enabled ? (emphasized ? 0.26 : 0.08) : 0)
    border.width: focused ? 2 : 1
    border.color: focused || (emphasized && control.enabled) ? theme.focusColor
                  : flat ? "transparent" : theme.rule

    // A dialog is hidden when these bindings first run. Its children's
    // effective visibility is then false. Restoring that value on a live
    // switch can permanently hide the native controls inside the open dialog.
    Binding {
        target: control.background
        property: "opacity"
        value: 0
        when: control.background !== null && !theme.nativeLook
    }
    // KDE can paint a button's text in its background. Supply a single
    // explicit label across styles whenever this custom surface is active.
    Binding {
        target: control.contentItem
        property: "opacity"
        value: 0
        when: drawLabel && control.contentItem !== null && !theme.nativeLook
    }
    Binding {
        target: picker ? control.indicator : null
        property: "opacity"
        value: 0
        when: picker && control.indicator !== null && !theme.nativeLook
    }
    Text {
        id: caption
        objectName: "accentLabel"
        visible: drawLabel
        anchors.fill: parent
        anchors.leftMargin: picker ? 10 : 2
        anchors.rightMargin: picker ? 22 : 2
        horizontalAlignment: picker ? Text.AlignLeft : Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        font: control.font
        textFormat: Text.PlainText
        text: picker ? control.displayText : control.text
        color: control.enabled ? theme.ink : theme.readable(theme.quiet, theme.base, 3)
    }
    Text {
        visible: picker
        anchors.right: parent.right
        anchors.rightMargin: 9
        anchors.verticalCenter: parent.verticalCenter
        text: "⌄"
        color: caption.color
    }
}
