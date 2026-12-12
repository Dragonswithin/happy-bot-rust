// SPDX-License-Identifier: MIT
// A native Plasma checkbox with the wizard's mascot indicator when a mascot is selected. At least Look.qml's
// `touchTarget` tall and wide, so a finger can press one without a label (roadmap Phase 27).
pragma ComponentBehavior: Bound
import QtQuick
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3

PlasmaComponents3.CheckBox {
    id: control
    readonly property var inheritedTheme: Look.controlTheme(parent, Kirigami.Theme.highlightColor)
    property color accent: inheritedTheme.accent
    property bool nativeLook: inheritedTheme.nativeLook
    implicitWidth: Math.max(Look.touchTarget, implicitBackgroundWidth + leftInset + rightInset,
                            implicitContentWidth + leftPadding + rightPadding,
                            implicitIndicatorWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                             implicitContentHeight + topPadding + bottomPadding,
                             implicitIndicatorHeight + topPadding + bottomPadding)

    Binding { target: control.indicator; property: "opacity"; value: 0; when: !control.nativeLook }
    Rectangle {
        visible: !control.nativeLook
        x: control.indicator.x
        y: control.indicator.y
        width: control.indicator.width
        height: control.indicator.height
        radius: Kirigami.Units.cornerRadius
        opacity: control.enabled ? 1 : 0.55
        color: control.checked ? control.accent
            : Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(control.accent, control.hovered ? 0.28 : 0.13))
        border.color: control.visualFocus ? Kirigami.Theme.textColor : control.accent
        border.width: control.visualFocus ? 2 : 1
        Kirigami.Icon {
            anchors.fill: parent
            visible: control.checked
            source: "dialog-ok-symbolic"
            isMask: true
            color: Look.onMascotAccent
        }
    }
}
