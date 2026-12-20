// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "messages.js" as Messages

GridLayout {
    id: line
    required property SensorRules rules
    required property string name
    required property string label
    required property string unit
    required property var bounds
    required property var limit
    required property var defaultLimit
    required property real initial
    property bool active: limit != null
    property bool atDefault: limit === defaultLimit
    property var constrain: value => value
    readonly property bool compact: width < Kirigami.Units.gridUnit * 25
    readonly property real displayed: slider.moving ? slider.preview : limit ?? initial
    signal toggled(bool on)
    signal adjusted(real value)
    signal reset()
    signal invalid()
    columnSpacing: Kirigami.Units.smallSpacing
    rowSpacing: 0
    Layout.fillWidth: true

    SetupCheckBox {
        objectName: "sensorEnabled-" + line.name
        Layout.row: 0
        Layout.column: 0
        Layout.fillWidth: line.compact
        Layout.preferredWidth: Kirigami.Units.gridUnit * 8
        Layout.minimumWidth: 0
        text: line.label
        checked: line.active
        onToggled: line.toggled(checked)
        onVisualFocusChanged: if (visualFocus) line.rules.reveal(line)
    }

    ThemedControls.Slider {
        id: slider
        objectName: "sensorSlider-" + line.name
        Layout.row: line.compact ? 1 : 0
        Layout.column: line.compact ? 0 : 1
        Layout.columnSpan: line.compact ? 3 : 1
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        enabled: line.active
        opacity: enabled ? 1 : 0.4
        wheelEnabled: false
        from: line.bounds.from
        to: line.bounds.to
        stepSize: line.bounds.step
        snapMode: QQC2.Slider.SnapAlways
        Accessible.name: line.label + " " + line.unit
        onVisualFocusChanged: if (visualFocus) line.rules.reveal(line)
        // Keep the thumb and the readout live but commit only on release.
        property bool moving: false
        property real preview: 0
        onMoved: {
            moving = true;
            preview = line.constrain(Number(value.toFixed(6)));
            if (value !== preview) value = preview;
            if (!pressed) finish();
        }
        onPressedChanged: {
            if (pressed) line.rules.pressedSlider = slider;
            else {
                if (line.rules.pressedSlider === slider) line.rules.pressedSlider = null;
                if (moving) finish();
            }
        }
        function finish() {
            if (preview !== line.limit) line.adjusted(preview);
            moving = false;
        }
        Binding {
            target: slider
            property: "value"
            value: line.limit ?? line.initial
            when: !slider.moving && !slider.pressed
            restoreMode: Binding.RestoreNone
        }
    }

    RowLayout {
        Layout.row: 0
        Layout.column: line.compact ? 1 : 2
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            visible: !line.active
            Layout.preferredWidth: Kirigami.Units.gridUnit * 4.3
            Layout.minimumWidth: 0
            text: Messages.i18n("Off")
            horizontalAlignment: Text.AlignHCenter
        }
        SensorField {
            objectName: "sensorValue-" + line.name
            Layout.preferredWidth: Kirigami.Units.gridUnit * 4.3
            enabled: line.active
            visible: line.active
            horizontalAlignment: TextInput.AlignHCenter
            Accessible.name: Messages.i18n("Exact value for %1 in %2", line.label, line.unit)
            inputMethodHints: Qt.ImhFormattedNumbersOnly
            savedText: String(line.displayed).replace(".", Qt.locale().decimalPoint)
            onActiveFocusChanged: if (activeFocus) line.rules.reveal(line)
            onSubmitted: raw => {
                const n = Number(raw.replace(Qt.locale().decimalPoint, "."));
                if (!raw || !Number.isFinite(n) || Math.abs(n) > 1e12) line.invalid();
                else if (n !== line.limit) line.adjusted(n);
            }
        }
        QQC2.Label {
            text: line.unit
            opacity: line.active ? 1 : 0
            Layout.preferredWidth: Math.max(implicitWidth, Kirigami.Units.gridUnit * 1.6)
        }
    }

    ThemedControls.Button {
        objectName: "sensorReset-" + line.name
        Layout.row: 0
        Layout.column: line.compact ? 2 : 3
        text: Messages.i18n("Reset")
        Layout.preferredWidth: Math.max(Look.touchTarget, implicitContentWidth + leftPadding + rightPadding)
        enabled: !line.atDefault
        Accessible.name: line.defaultLimit == null ? Messages.i18n("Reset %1 to off", line.label)
            : Messages.i18n("Reset %1 to %2 %3", line.label, line.defaultLimit, line.unit)
        onClicked: line.reset()
        onVisualFocusChanged: if (visualFocus) line.rules.reveal(line)
        AssistantToolTip {
            text: parent.Accessible.name
            visible: parent.hovered || parent.visualFocus
        }
    }
}
