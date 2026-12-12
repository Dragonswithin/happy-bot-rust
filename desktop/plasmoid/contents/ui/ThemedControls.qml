// SPDX-License-Identifier: MIT
// Shared controls for the panel, popup and settings. Keep KDE's control and
// input behavior, and draw mascot colors over the same geometry. Every control
// here is at least Look.qml's `touchTarget` in each direction it is pressed in
// (a SpinBox's +/− too), so one layout suits a finger and a mouse (roadmap
// Phase 27); `tests/tst_TouchTargets.qml` walks the pages for anything smaller.
import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as Plasma
import org.kde.plasma.extras as PlasmaExtras

QtObject {
    component Plate: PopupControlBackground {
        id: plate
        required property var control
        property var themeOwner: control.parent
        // The owner's desktop accent; a control being torn down (no parent left) falls back to its own.
        readonly property var theme: Look.controlTheme(themeOwner, themeOwner?.Kirigami?.Theme?.highlightColor ?? Kirigami.Theme.highlightColor)
        nativeLook: theme.nativeLook
        accent: theme.accent
        anchors.fill: parent
        z: -1
        visible: !nativeLook
        // The accent border marks keyboard focus (as KDE draws it: not after a click) and a checked
        // toggle, so a pinned or selected button stays distinct from one the pointer is only over.
        emphasized: !!control.visualFocus || !!control.checked  // a dropdown has no `checked`
        highlighted: control.hovered || control.down || control.checked || !!control.highlighted
        border.width: emphasized ? 2 : 1
        opacity: control.enabled ? 1 : 0.55
        // Mascot highlight backgrounds are lightly tinted and use ordinary
        // foreground text even when KDE marks the control as selected.
        Binding {
            target: plate.control.contentItem?.Kirigami.Theme ?? null
            property: "highlightedTextColor"
            value: plate.control.Kirigami.Theme.textColor
            when: !plate.nativeLook
        }
        Binding { target: plate.control.background; property: "opacity"; value: 0; when: !plate.nativeLook }
    }

    component Button: Plasma.Button {
        id: button
        icon.width: Kirigami.Units.iconSizes.small
        icon.height: Kirigami.Units.iconSizes.small
        icon.color: buttonPlate.nativeLook ? "transparent" : Look.iconInk(Kirigami.Theme.textColor, buttonPlate.accent)
        implicitWidth: Math.max(Look.touchTarget, implicitBackgroundWidth + leftInset + rightInset,
                                implicitContentWidth + leftPadding + rightPadding)
        implicitHeight: Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                                 implicitContentHeight + topPadding + bottomPadding)
        Plate { id: buttonPlate; control: button }
    }
    component ToolButton: Plasma.ToolButton {
        id: tool
        icon.width: Kirigami.Units.iconSizes.smallMedium
        icon.height: Kirigami.Units.iconSizes.smallMedium
        icon.color: toolPlate.nativeLook ? "transparent" : Look.iconInk(Kirigami.Theme.textColor, toolPlate.accent)
        implicitWidth: Math.max(Look.touchTarget, implicitBackgroundWidth + leftInset + rightInset,
                                implicitContentWidth + leftPadding + rightPadding)
        implicitHeight: Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                                 implicitContentHeight + topPadding + bottomPadding)
        Plate { id: toolPlate; control: tool }
    }
    component MenuItem: QQC2.MenuItem {
        id: action
        icon.width: Kirigami.Units.iconSizes.small
        icon.height: Kirigami.Units.iconSizes.small
        icon.color: menuPlate.nativeLook ? "transparent" : Look.iconInk(Kirigami.Theme.textColor, menuPlate.accent)
        implicitHeight: Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                                 implicitContentHeight + topPadding + bottomPadding,
                                 implicitIndicatorHeight + topPadding + bottomPadding)
        Plate {
            id: menuPlate
            control: action
            themeOwner: action.menu ?? action.parent
            opacity: action.highlighted || action.hovered || action.down || action.visualFocus ? 1 : 0
        }
    }
    component ItemDelegate: QQC2.ItemDelegate {
        id: row
        implicitHeight: Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                                 implicitContentHeight + topPadding + bottomPadding,
                                 implicitIndicatorHeight + topPadding + bottomPadding)
        property var themeOwner: parent
        Plate {
            themeOwner: row.themeOwner
            control: row
            opacity: row.highlighted || row.checked || row.hovered || row.down || row.visualFocus ? 1 : 0
        }
    }

    // KDE creates the reveal, clear and shortcut-record buttons internally.
    // Decorate the existing buttons so their authorization, accessible labels
    // and key handling stay with the framework.
    component EmbeddedButtons: Instantiator {
        id: decorator
        required property Item host
        function buttons(item) {
            let found = [];
            for (const child of item.children) {
                if (child instanceof QQC2.AbstractButton) found.push(child);
                else found = found.concat(buttons(child));
            }
            return found;
        }
        model: buttons(host)
        delegate: Plate {
            required property var modelData
            control: modelData
            parent: modelData
        }
    }

    component Field: SetupFieldSurface {
        readonly property var theme: Look.controlTheme(field.parent, Kirigami.Theme.highlightColor)
        accent: theme.accent
        nativeLook: theme.nativeLook
    }
    component TextField: Plasma.TextField {
        id: input
        implicitHeight: Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                                 contentHeight + topPadding + bottomPadding)
        Field { field: input }
    }
    component PasswordField: PlasmaExtras.PasswordField {
        id: password
        Field { field: password }
        EmbeddedButtons { host: password }
    }
    component SearchField: Kirigami.SearchField {
        id: search
        Field { field: search }
        EmbeddedButtons { host: search }
    }
    component TextArea: QQC2.TextArea {
        id: area
        Field { field: area }
    }
    component BusyIndicator: QQC2.BusyIndicator {
        id: busy
        readonly property var theme: Look.controlTheme(parent, parent ? parent.Kirigami.Theme.highlightColor : Look.Kirigami.Theme.highlightColor)
        Binding { target: busy.Kirigami.Theme; property: "textColor"; value: busy.theme.accent; when: !busy.theme.nativeLook }
        Binding { target: busy; property: "palette.dark"; value: busy.theme.accent; when: !busy.theme.nativeLook }
    }

    component ProgressBar: QQC2.ProgressBar {
        id: progress
        readonly property var theme: Look.controlTheme(parent, Kirigami.Theme.highlightColor)
        Binding { target: progress.background; property: "opacity"; value: 0; when: !progress.theme.nativeLook }
        Binding { target: progress.contentItem; property: "opacity"; value: 0; when: !!progress.contentItem && !progress.theme.nativeLook }
        Rectangle {
            id: trough
            visible: !progress.theme.nativeLook
            anchors.verticalCenter: parent.verticalCenter
            x: progress.leftPadding
            width: progress.availableWidth
            height: Kirigami.Units.smallSpacing
            radius: height / 2
            color: Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(progress.theme.accent, 0.24))
            Rectangle {
                property real phase: 0.5
                width: trough.width * (progress.indeterminate ? 0.25 : progress.position)
                height: trough.height
                x: (trough.width - width) * (progress.indeterminate ? phase : progress.mirrored ? 1 : 0)
                radius: trough.radius
                color: progress.theme.accent
                SequentialAnimation on phase {
                    running: trough.visible && progress.indeterminate && Kirigami.Units.longDuration > 1
                    loops: Animation.Infinite
                    NumberAnimation { to: 1; duration: 700 }
                    NumberAnimation { to: 0; duration: 700 }
                }
            }
        }
    }

    component StepSign: Text {
        required property var step
        required property var surface
        visible: !surface.nativeLook
        parent: surface.control
        x: step.indicator.x
        y: step.indicator.y + (step.indicator.height - height) / 2
        width: step.indicator.width
        height: Kirigami.Units.iconSizes.small
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        font.pixelSize: Kirigami.Units.iconSizes.small
        Accessible.ignored: true
        color: step.hovered || step.pressed ? surface.accent : Kirigami.Theme.textColor
        opacity: step.indicator.enabled ? 1 : 0.5
        Binding { target: step.indicator; property: "opacity"; value: 0; when: !surface.nativeLook }
    }
    component SpinBox: Plasma.SpinBox {
        wheelEnabled: false  // scrolling a page over it must not change a saved number (tests/test_number_boxes.py)
        id: spin
        // Plasma draws the +/− one grid unit wide: widen them, and the box with them, to a fingertip.
        Binding { target: spin.up.indicator; property: "implicitWidth"; value: Look.touchTarget }
        Binding { target: spin.down.indicator; property: "implicitWidth"; value: Look.touchTarget }
        Binding { target: spin.up.indicator; property: "implicitHeight"; value: Look.touchTarget }
        Binding { target: spin.down.indicator; property: "implicitHeight"; value: Look.touchTarget }
        implicitHeight: Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                                 implicitContentHeight + topPadding + bottomPadding)
        Plate { id: plate; control: spin; highlighted: spin.hovered || spin.activeFocus }
        Binding { target: spin.contentItem; property: "selectionColor"; value: plate.accent; when: !plate.nativeLook }
        Binding { target: spin.contentItem; property: "selectedTextColor"; value: Look.onMascotAccent; when: !plate.nativeLook }
        StepSign { surface: plate; step: spin.up; text: "+" }
        StepSign { surface: plate; step: spin.down; text: "−" }
    }

    // The native indicator still defines the hit target and the label's inset.
    component ChoiceIndicator: Rectangle {
        id: mark
        required property var control
        property bool sliding: false
        readonly property var theme: Look.controlTheme(control.parent, Kirigami.Theme.highlightColor)
        visible: !theme.nativeLook
        x: control.indicator.x
        y: control.indicator.y
        width: control.indicator.width
        height: control.indicator.height
        radius: height / 2
        opacity: control.enabled ? 1 : 0.55
        color: Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(theme.accent, control.checked ? 0.4 : 0.14))
        border.color: control.visualFocus ? Kirigami.Theme.textColor : theme.accent
        border.width: control.visualFocus ? 2 : 1
        Binding { target: mark.control.indicator; property: "opacity"; value: 0; when: !mark.theme.nativeLook }
        Rectangle {
            height: Math.max(0, parent.height - 6)
            width: height
            radius: height / 2
            y: 3
            x: mark.sliding ? 3 + (parent.width - width - 6) * mark.control.visualPosition : (parent.width - width) / 2
            visible: mark.sliding || mark.control.checked
            color: mark.control.checked ? mark.theme.accent : Kirigami.Theme.textColor
        }
    }
    component RadioButton: QQC2.RadioButton {
        id: radio
        implicitHeight: Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                                 implicitContentHeight + topPadding + bottomPadding,
                                 implicitIndicatorHeight + topPadding + bottomPadding)
        ChoiceIndicator { control: radio }
    }
    component Switch: Plasma.Switch {
        id: toggle
        implicitHeight: Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                                 implicitContentHeight + topPadding + bottomPadding,
                                 implicitIndicatorHeight + topPadding + bottomPadding)
        ChoiceIndicator { control: toggle; sliding: true }
    }
    component Slider: Plasma.Slider {
        id: slider
        // The track stays thin; the area a finger presses is a fingertip tall.
        implicitHeight: horizontal ? Math.max(Look.touchTarget, implicitBackgroundHeight + topInset + bottomInset,
                                              implicitHandleHeight + topPadding + bottomPadding)
                                   : implicitBackgroundHeight + topInset + bottomInset
        readonly property var theme: Look.controlTheme(parent, Kirigami.Theme.highlightColor)
        Binding { target: slider.background; property: "opacity"; value: 0; when: !slider.theme.nativeLook }
        Rectangle {
            id: track
            z: -0.5
            visible: !slider.theme.nativeLook
            x: slider.background.x
            y: slider.background.y
            width: slider.background.width
            height: slider.background.height
            radius: Math.min(width, height) / 2
            color: Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(slider.theme.accent, 0.25))
            Rectangle {
                width: slider.horizontal ? track.width * slider.position : track.width
                height: slider.vertical ? track.height * slider.position : track.height
                x: slider.mirrored && slider.horizontal ? track.width - width : 0
                y: slider.vertical ? track.height - height : 0
                radius: track.radius
                color: slider.theme.accent
            }
        }
        Rectangle {
            parent: slider.handle
            anchors.centerIn: parent
            width: Math.min(parent.width, parent.height)
            height: width
            radius: width / 2
            visible: !slider.theme.nativeLook
            color: slider.theme.accent
            border.color: Kirigami.Theme.textColor
            border.width: slider.visualFocus ? 2 : 0
        }
    }
}
