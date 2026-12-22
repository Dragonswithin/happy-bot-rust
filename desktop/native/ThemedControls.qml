// SPDX-License-Identifier: MIT
// The Qt-only equivalents of the field and button primitives used by
// Kirigami. The shared field surfaces still provide their focus plates.
import QtQuick
import QtQuick.Controls as Controls
import ".." as Happy
import "../HappyBot/Bridge" as Bridge

QtObject {
    component Field: Controls.TextField {
        id: field
        readonly property var fieldTheme: Happy.Look.controlTheme(field, Theme.highlightColor)
        selectByMouse: true
        implicitHeight: Math.max(Happy.Look.touchTarget, contentHeight + topPadding + bottomPadding)
        Binding {
            target: field
            property: "palette.highlight"
            value: field.fieldTheme.accent
            when: !field.fieldTheme.nativeLook
        }
        Binding {
            target: field
            property: "palette.highlightedText"
            value: Happy.Look.onMascotAccent
            when: !field.fieldTheme.nativeLook
        }
    }
    component Action: Controls.ToolButton {
        id: button
        readonly property var buttonTheme: Happy.Look.controlTheme(parent, Theme.highlightColor)
        implicitWidth: Math.max(Happy.Look.touchTarget, implicitContentWidth + leftPadding + rightPadding)
        implicitHeight: Math.max(Happy.Look.touchTarget, implicitContentHeight + topPadding + bottomPadding)
        icon.width: Units.iconSizes.smallMedium
        icon.height: Units.iconSizes.smallMedium
        // `icon.color` may not read `icon` itself: all its parts share one change signal.
        readonly property bool plainIcon: Bridge.Icons.plain(icon.name, icon.width)
        icon.color: !plainIcon ? "transparent" : !enabled ? Theme.disabledTextColor
            : buttonTheme.nativeLook ? Theme.textColor : Happy.Look.iconInk(Theme.textColor, buttonTheme.accent)
        Binding {
            target: button
            property: "palette.highlight"
            value: button.buttonTheme.accent
            when: !button.buttonTheme.nativeLook
        }
    }
}
