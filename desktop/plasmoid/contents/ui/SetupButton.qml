// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3

PlasmaComponents3.Button {
    id: button
    readonly property var inheritedTheme: Look.controlTheme(parent, Kirigami.Theme.highlightColor)
    property color accent: inheritedTheme.accent
    property bool nativeLook: inheritedTheme.nativeLook
    property bool primary: false
    Accessible.name: text  // without this a "&" is lost

    leftPadding: Kirigami.Units.largeSpacing * 1.5
    rightPadding: leftPadding
    topPadding: Kirigami.Units.largeSpacing
    bottomPadding: topPadding
    font.weight: primary ? Font.DemiBold : Font.Normal

    // Native mode keeps the button supplied by the user's Plasma theme.
    states: State {
        name: "mascot"
        when: !button.nativeLook
        PropertyChanges {
            target: button
            background: mascotSurface
            contentItem: mascotLabel
        }
    }
    // Qt hides the previous delegates on replacement. Switching back restores
    // the native objects, but leaves both the label and background hidden.
    onContentItemChanged: if (contentItem && contentItem !== mascotLabel) contentItem.visible = true
    onBackgroundChanged: if (background && background !== mascotSurface) background.visible = true
    readonly property color mascotText: primary ? Look.onMascotAccent : button.Kirigami.Theme.textColor
    property Row mascotLabel: Row {
        visible: !button.nativeLook
        opacity: button.enabled ? 1 : 0.65
        spacing: button.spacing
        layoutDirection: button.mirrored ? Qt.RightToLeft : Qt.LeftToRight
        Kirigami.Icon {
            anchors.verticalCenter: parent.verticalCenter
            visible: button.icon.name !== ""
            source: button.icon.name
            width: Kirigami.Units.iconSizes.small
            height: width
            isMask: true
            color: button.primary ? button.mascotText : Look.iconInk(button.mascotText, button.accent)
        }
        QQC2.Label {
            anchors.verticalCenter: parent.verticalCenter
            text: button.text
            font: button.font
            color: button.mascotText
        }
    }
    property Rectangle mascotSurface: Rectangle {
        visible: !button.nativeLook
        radius: Kirigami.Units.cornerRadius * 2
        opacity: button.enabled ? 1 : 0.55
        color: button.primary
            ? (button.down ? Qt.darker(button.accent, 1.13) : button.hovered ? Qt.lighter(button.accent, 1.10) : button.accent)
            : Qt.tint(button.Kirigami.Theme.backgroundColor, Qt.alpha(button.accent, button.down || button.checked ? 0.38 : button.hovered ? 0.28 : 0.17))
        border.width: button.visualFocus ? 2 : 1
        border.color: button.visualFocus ? button.mascotText : Qt.alpha(button.accent, button.primary ? 1 : 0.75)
    }
}
