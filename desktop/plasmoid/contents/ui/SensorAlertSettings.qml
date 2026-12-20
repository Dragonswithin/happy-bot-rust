// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import "messages.js" as Messages
import "SensorLimits.js" as Limits

ColumnLayout {
    id: editor
    required property SensorRules rules
    required property string sensorId
    required property var sensor
    readonly property bool smart: sensorId.startsWith("smart:")
    readonly property var current: rules.latest(sensorId)
    readonly property var rule: current.rule
    readonly property bool ignored: rule?.mode === "ignore"
    readonly property var limits: Limits.limits(sensor, rule)
    readonly property var defaults: Limits.defaults(sensor)
    readonly property var remembered: current.remembered
    readonly property var labels: [Messages.i18n("Low warning"), Messages.i18n("High warning"), Messages.i18n("Critical alarm")]
    readonly property real offset: rule?.offset ?? 0
    readonly property string note: rule?.note || ""
    readonly property alias optionsPanel: extra
    // The sample continues changing while the user drags. Keep the scale
    // stable during the gesture. Include any saved custom limits.
    property var firstSample
    readonly property var bounds: Limits.scale(firstSample ?? sensor, limits)
    Component.onCompleted: firstSample = sensor
    readonly property var preview: {
        if (smart || !sensorId) return sensor;
        if (ignored) return Object.assign({}, sensor, {mode:"ignore", value:null, low:null, high:null, critical:null, alarm:""});
        const values = Object.assign({}, limits);
        let mode = rule?.mode || "recommended";
        for (let i = 0; i < points.count; i++) {
            const point = points.itemAt(i);
            if (point?.active && point.displayed !== point.limit) {
                values[point.name] = point.displayed;
                mode = "custom";
            }
        }
        return Object.assign({}, sensor, values, {mode, value:sensor.raw != null ? sensor.raw + offset : sensor.value});
    }
    readonly property bool muted: smart ? rules.session.ui?.notify_smart === false
        : sensor.unit === "°C" && rules.session.ui?.notify_temperature === false
    spacing: Kirigami.Units.smallSpacing

    function invalidNumber() {
        rules.report(sensorId, Messages.i18n("Enter a number for this reading."));
    }

    function changeLimit(key, value, remember) {
        const next = Object.assign({}, limits, {[key]: value});
        if (!Limits.ordered(next)) {
            rules.report(sensorId, Messages.i18n("Keep low warning at or below high warning, and critical alarm at or above both."));
            return;
        }
        const disabled = Object.assign({}, remembered, {[key]: remember ? limits[key] : null});
        rules.save(sensorId, Limits.rule(sensor, next, offset, note), disabled);
    }

    function setSmart(on, count) {
        if (!Number.isSafeInteger(count) || count < 1) {
            rules.report(sensorId, Messages.i18n("Enter a positive whole number of new errors."));
            return;
        }
        rules.save(sensorId, on && count === 1 ? null : {enabled: on, error_step: count});
    }

    QQC2.Label {
        visible: editor.muted
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: editor.smart ? Messages.i18n("Drive notifications are off in Settings → Notifications.")
                           : Messages.i18n("Temperature notifications are off in Settings → Notifications.")
    }
    Repeater {
        id: points
        model: editor.smart || editor.ignored ? 0 : Limits.keys.length
        SensorLimit {
            required property int index
            rules: editor.rules
            name: Limits.keys[index]
            label: editor.labels[index]
            unit: editor.sensor.unit || ""
            limit: editor.limits[name]
            defaultLimit: editor.defaults[name]
            atDefault: limit === defaultLimit && editor.remembered[name] == null
            bounds: editor.bounds
            initial: Limits.initial(editor.sensor, name, editor.limits, bounds, editor.remembered[name])
            constrain: value => Limits.clamp(name, value, editor.limits)
            onToggled: on => editor.changeLimit(name, on ? initial : null, !on)
            onAdjusted: value => editor.changeLimit(name, value, false)
            onReset: editor.changeLimit(name, defaultLimit, false)
            onInvalid: editor.invalidNumber()
        }
    }

    Loader {
        Layout.fillWidth: true
        active: editor.smart
        visible: active
        sourceComponent: ColumnLayout {
            SensorLimit {
                id: smartLimit
                rules: editor.rules
                name: "smart"
                label: Messages.i18n("SMART alerts")
                unit: Messages.i18np("error", "errors", smartLimit.displayed)
                limit: editor.rule?.error_step ?? 1
                defaultLimit: 1
                active: editor.rule?.enabled !== false
                atDefault: active && limit === 1
                bounds: ({from: 1, to: Math.max(50, limit), step: 1})
                initial: 1
                onToggled: on => editor.setSmart(on, limit)
                onAdjusted: value => editor.setSmart(true, value)
                onReset: editor.setSmart(true, 1)
                onInvalid: editor.invalidNumber()
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                text: Messages.i18n("Report drive warnings and alert after this many new error log entries.")
            }
            // With just one drive the group control already targets it.
            SmartAccess {
                objectName: "driveAccess-" + (editor.sensor.id || "")
                Layout.fillWidth: true
                drive: editor.rules.driveCount > 1 ? editor.sensor : null
                client: editor.rules.session
                onChanged: editor.rules.refreshRequested()
            }
        }
    }

    RowLayout {
        visible: !editor.smart
        Layout.fillWidth: true
        ThemedControls.ToolButton {
            id: options
            objectName: "sensorOptions"
            checkable: true
            icon.name: checked ? "go-up" : "go-down"
            text: Messages.i18n("Sensor options")
            onActiveFocusChanged: if (activeFocus) editor.rules.reveal(this)
        }
        Item { Layout.fillWidth: true }
        SetupCheckBox {
            objectName: "sensorIgnore"
            text: Messages.i18n("Ignore sensor")
            checked: editor.ignored
            onActiveFocusChanged: if (activeFocus) editor.rules.reveal(this)
            onToggled: {
                let next = {mode: "ignore"};
                const disabled = Object.assign({}, editor.remembered);
                if (checked) disabled.savedRule = editor.rule;
                else next = Object.assign({mode: "recommended"}, disabled.savedRule);
                if (editor.note) next.note = editor.note;
                else delete next.note;
                editor.rules.save(editor.sensorId, !next.note && next.mode === "recommended" ? null : next, disabled);
            }
        }
    }
    ColumnLayout {
        id: extra
        Layout.fillWidth: true
        visible: !editor.smart && options.checked
        QQC2.Label {
            visible: !!text
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            text: [editor.sensor.raw != null ? Messages.i18n("Raw reading %1 %2", editor.sensor.raw, editor.sensor.unit) : "",
                   editor.sensor.advisory_high != null
                       ? Messages.i18n("Recommended mode also warns after one minute above %1 °C.", editor.sensor.advisory_high) : "",
                   editor.sensor.device === "acpitz"
                       ? Messages.i18n("Firmware reports this thermal zone without a component name.") : ""].filter(Boolean).join(" · ")
        }
        RowLayout {
            visible: !editor.ignored
            QQC2.Label { id: offsetLabel; text: Messages.i18n("Reading offset") }
            SensorField {
                objectName: "sensorOffset"
                Layout.fillWidth: true
                Accessible.name: offsetLabel.text
                inputMethodHints: Qt.ImhFormattedNumbersOnly
                savedText: String(editor.offset).replace(".", Qt.locale().decimalPoint)
                onActiveFocusChanged: if (activeFocus) editor.rules.reveal(this)
                onSubmitted: raw => {
                    const n = Number(raw.replace(Qt.locale().decimalPoint, "."));
                    if (!Number.isFinite(n) || Math.abs(n) > 1e12) editor.invalidNumber();
                    else if (n !== editor.offset)
                        editor.rules.save(editor.sensorId, Limits.rule(editor.sensor, editor.limits, n, editor.note));
                }
            }
            QQC2.Label { text: editor.sensor.unit || "" }
        }
        SensorField {
            objectName: "sensorNote"
            Layout.fillWidth: true
            Accessible.name: Messages.i18n("Sensor note")
            maximumLength: 160
            placeholderText: Messages.i18n("Sensor note, e.g. fan beside the drive bays")
            savedText: editor.note
            onActiveFocusChanged: if (activeFocus) editor.rules.reveal(this)
            onSubmitted: value => {
                if (value === editor.note) return;
                const next = Object.assign({mode: "recommended"}, editor.rule);
                if (value) next.note = value;
                else delete next.note;
                editor.rules.save(editor.sensorId, !next.note && next.mode === "recommended" ? null : next);
            }
        }
        // A pre-existing custom rule may have no thresholds but still
        // suppress a sustained advisory. Give it a way back to recommended.
        ThemedControls.Button {
            objectName: "sensorDefaults"
            enabled: editor.ignored || editor.rule?.mode === "custom"
            text: Messages.i18n("Restore sensor defaults")
            onActiveFocusChanged: if (activeFocus) editor.rules.reveal(this)
            onClicked: editor.rules.save(editor.sensorId, editor.note ? {mode: "recommended", note: editor.note} : null, {})
            AssistantToolTip {
                text: Messages.i18n("Restore recommended alerts and clear the offset. Keep the sensor note.")
                visible: parent.hovered || parent.visualFocus
            }
        }
    }
}
