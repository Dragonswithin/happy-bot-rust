// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import QtQuick.Controls as QQC2

ColumnLayout {
    id: editor
    required property var store
    readonly property var controlAppearance: store.settings?.ui
    signal applyRule(string key, var rule)
    property var channels: []
    property string problem: ""
    property bool loading: false
    readonly property var selected: channels[picker.currentIndex]
    readonly property bool smart: selected?.smart === true
    function load() {
        loading = true;
        const previous = selected?.id;
        store.client.request("GET", "/system/overview", null, data => {
            const health = data.health;
            channels = [...(health?.sensors || []), ...(health?.drives || []).map(d =>
                ({id:"smart:" + d.id, device:d.label, label:Messages.i18n("SMART warnings"), smart:true, known:d.known, drive:d}))];
            picker.currentIndex = channels.length ? Math.max(0, channels.findIndex(c => c.id === previous)) : -1;
            populate();
            loading = false;
            problem = channels.length ? "" : Messages.i18n("No readings available yet. Refresh to check again.");
        }, data => { loading = false; problem = data?.error || Messages.i18n("Could not read hardware sensors."); });
    }
    function populate() {
        if (!selected) return;
        const rule = store.settings?.ui?.sensor_rules?.[selected.id] || {};
        mode.currentIndex = rule.mode === "ignore" ? 2 : rule.mode === "custom" ? 1 : 0;
        for (const field of [low, high, critical, offset]) {
            const val = rule.mode === "custom" ? rule[field.key] : selected.recommended?.[field.key];
            field.text = val == null ? "" : String(val);
        }
        note.text = rule.note || "";
        driveEnabled.checked = rule.enabled !== false;
        step.text = String(rule.error_step || 1);
        problem = "";
    }
    function save() {
        let rule = null;
        if (smart) {
            const n = Number(step.text);
            if (!Number.isSafeInteger(n) || n < 1) {
                problem = Messages.i18n("Enter a positive whole number of new errors.");
                return;
            }
            if (!driveEnabled.checked || n !== 1) rule = {enabled:driveEnabled.checked, error_step:n};
        } else if (mode.currentIndex === 2) {
            rule = {mode:"ignore"};
        } else if (mode.currentIndex === 1) {
            rule = {mode:"custom"};
            for (const field of [low, high, critical, offset]) {
                if (!field.text.trim()) continue;
                const n = Number(field.text.trim().replace(Qt.locale().decimalPoint, "."));
                if (!Number.isFinite(n)) { problem = Messages.i18n("Enter a number or leave the field empty."); return; }
                rule[field.key] = n;
            }
            const limits = [rule.low, rule.high, rule.critical].filter(n => n !== undefined);
            if (limits.some((n, i) => i > 0 && n < limits[i - 1])) {
                problem = Messages.i18n("Low, high and critical limits must be in that order.");
                return;
            }
        }
        problem = "";
        if (!smart && note.text.trim()) {
            if (!rule) rule = {mode:"recommended"};
            rule.note = note.text.trim();
        }
        applyRule(selected.id, rule);
    }
    Component.onCompleted: load()

    AssistantComboBox {
        id: picker
        objectName: "sensorRulePicker"
        Layout.fillWidth: true
        Accessible.name: Messages.i18n("Sensor or drive")
        model: editor.channels.map(c => [c.device, c.friendly, c.label,
            editor.store.settings?.ui?.sensor_rules?.[c.id]?.note].filter(Boolean).join(" · "))
        onActivated: editor.populate()
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: !!editor.selected
        wrapMode: Text.Wrap
        text: {
            const s = editor.selected;
            if (!s) return "";
            if (s.smart) return s.known ? Messages.i18n("Recommended: report drive warnings and each new error log entry.")
                                        : (s.drive.access_note || (s.drive.can_grant ? Messages.i18n("Permission is needed to check this drive.") : Messages.i18n("SMART is unavailable for this drive.")));
            const r = s.recommended || {};
            const limits = [r.low != null ? Messages.i18n("low %1", r.low) : "", r.high != null ? Messages.i18n("high %1", r.high) : "",
                            r.critical != null ? Messages.i18n("critical %1", r.critical) : ""].filter(Boolean);
            const identity = s.device === "acpitz" ? Messages.i18n("Firmware reports this thermal zone without a component name.") + " " : "";
            return identity + (s.raw != null ? Messages.i18n("Sensor reading: %1 %2.", s.raw, s.unit) : Messages.i18n("Reading unavailable.")) + " "
                + (limits.length ? (s.suggested ? Messages.i18n("Happy Bot starting limits (%1): %2.", s.unit, limits.join(", "))
                                               : Messages.i18n("Device limits (%1): %2.", s.unit, limits.join(", ")))
                                 : Messages.i18n("No recommended limits for this channel. Choose custom limits to set an alarm."))
                + (s.advisory_high != null ? " " + Messages.i18n("Recommended mode also warns after one minute above %1 °C.", s.advisory_high) : "");
        }
    }
    QQC2.Label {
        id: noteLabel
        visible: !!editor.selected && !editor.smart
        text: Messages.i18n("Sensor note")
    }
    ThemedControls.TextField {
        id: note
        objectName: "sensorNote"
        visible: noteLabel.visible
        Layout.fillWidth: true
        Accessible.name: noteLabel.text
        maximumLength: 160
        placeholderText: Messages.i18n("Optional, e.g. fan beside the drive bays")
    }
    AssistantComboBox {
        id: mode
        objectName: "sensorRuleMode"
        Layout.fillWidth: true
        visible: !!editor.selected && !editor.smart
        Accessible.name: Messages.i18n("Alert mode")
        model: [editor.selected?.unit === "°C" ? Messages.i18n("Use recommended limits") : Messages.i18n("Readings only (recommended)"), Messages.i18n("Use custom limits"), Messages.i18n("Ignore this sensor")]
    }
    component LimitField: ThemedControls.TextField {
        required property string key
        Layout.fillWidth: true
        placeholderText: key === "offset" ? "0" : Messages.i18n("Off")
        selectByMouse: true
    }
    GridLayout {
        columns: 2
        Layout.fillWidth: true
        visible: !!editor.selected && !editor.smart && mode.currentIndex === 1
        QQC2.Label { id: lowLabel; text: Messages.i18n("Low warning") }
        LimitField { id: low; key: "low"; Accessible.name: lowLabel.text }
        QQC2.Label { id: highLabel; text: Messages.i18n("High warning") }
        LimitField { id: high; key: "high"; objectName: "sensorHighLimit"; Accessible.name: highLabel.text }
        QQC2.Label { id: criticalLabel; text: Messages.i18n("Critical high") }
        LimitField { id: critical; key: "critical"; Accessible.name: criticalLabel.text }
        QQC2.Label { id: offsetLabel; text: Messages.i18n("Reading offset") }
        LimitField { id: offset; key: "offset"; Accessible.name: offsetLabel.text }
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: !!editor.selected && !editor.smart && mode.currentIndex === 1
        wrapMode: Text.Wrap
        text: Messages.i18n("Values use %1. Happy Bot adds the offset before comparing the reading with your limits. Leave a limit empty to turn it off.", editor.selected?.unit || "")
    }
    Loader {
        active: editor.smart
        Layout.fillWidth: true
        visible: active
        sourceComponent: SmartAccess {
            drive: editor.selected?.drive
            client: editor.store.client
            onChanged: editor.load()
        }
    }
    SetupCheckBox { id: driveEnabled; visible: editor.smart; text: Messages.i18n("Alert on this drive’s SMART warnings") }
    QQC2.Label { id: countLabel; visible: editor.smart && driveEnabled.checked; text: Messages.i18n("New error log entries before alerting") }
    ThemedControls.TextField { id: step; visible: countLabel.visible; Accessible.name: countLabel.text; Layout.fillWidth: true }
    QQC2.Label { visible: !!editor.problem; Layout.fillWidth: true; wrapMode: Text.Wrap; text: editor.problem }
    RowLayout {
        ThemedControls.Button {
            objectName: "saveSensorRule"
            visible: !!editor.selected
            enabled: !editor.loading
            text: Messages.i18n("Save sensor settings")
            onClicked: editor.save()
        }
        ThemedControls.Button {
            enabled: !editor.loading
            text: Messages.i18n("Refresh readings")
            onClicked: editor.load()
        }
    }
}
