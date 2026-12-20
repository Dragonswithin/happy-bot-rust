// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as Plasma

ColumnLayout {
    id: list
    required property var channels
    required property color accent
    required property SensorRules rules
    readonly property var groups: {
        const result = [];
        for (const row of channels) {
            let group = result[result.length - 1];
            if (!group || group.device !== row.device) {
                group = {device: row.device, rows: []};
                result.push(group);
            }
            group.rows.push(row);
        }
        return result;
    }
    spacing: Kirigami.Units.largeSpacing

    function deviceName(device) {
        if (device === "amdgpu") return Messages.i18n("AMD graphics");
        if (device === "cros_ec") return Messages.i18n("Embedded controller");
        const port = /^ucsi_source_psy_USBC\d+:(\d+)$/.exec(device);
        return port ? Messages.i18n("USB-C port %1", Number(port[1])) : device || Messages.i18n("Sensors");
    }
    function readingName(row) {
        const fan = /^fan(\d+)$/.exec(row.label);
        if (fan && row.unit === "RPM") return Messages.i18n("Fan %1", fan[1]);
        if (row.friendly === "USB-C supply current") return Messages.i18n("Supply current");
        if (row.friendly === "USB-C supply voltage") return Messages.i18n("Supply voltage");
        return row.friendly || row.label || "";
    }

    ThemedControls.Button {
        id: details
        objectName: "otherSensorDetails"
        Layout.alignment: Qt.AlignRight
        checkable: true
        text: checked ? Messages.i18n("Hide sensor details") : Messages.i18n("Show sensor details")
    }
    Repeater {
        model: list.groups.length
        Rectangle {
            id: deviceCard
            required property int index
            readonly property var group: list.groups[index] || {device:"", rows:[]}
            Layout.fillWidth: true
            implicitHeight: content.implicitHeight + 2 * Kirigami.Units.largeSpacing
            radius: Kirigami.Units.cornerRadius * 2
            color: Kirigami.Theme.backgroundColor
            border.color: Qt.alpha(Kirigami.Theme.textColor, 0.16)
            ColumnLayout {
                id: content
                anchors.fill: parent
                anchors.margins: Kirigami.Units.largeSpacing
                spacing: Kirigami.Units.smallSpacing
                RowLayout {
                    Layout.fillWidth: true
                    Kirigami.Icon {
                        Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                        Layout.preferredHeight: Layout.preferredWidth
                        source: deviceCard.group.device === "amdgpu" ? "monitor-symbolic"
                            : deviceCard.group.device?.startsWith("ucsi_") ? "drive-removable-media-usb-symbolic" : "computer-symbolic"
                        fallback: "speedometer-symbolic"
                        color: list.accent
                        isMask: true
                        Accessible.ignored: true
                    }
                    Kirigami.Heading {
                        level: 4
                        Layout.fillWidth: true
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        text: list.deviceName(deviceCard.group.device)
                    }
                }
                Repeater {
                    model: deviceCard.group.rows.length
                    SensorRow {
                        id: channel
                        required property int index
                        readonly property var row: deviceCard.group.rows[index] || {}
                        sensor: row
                        rules: list.rules
                        title: list.readingName(row)
                        RowLayout {
                            Layout.fillWidth: true
                            Plasma.Label {
                                Layout.fillWidth: true
                                textFormat: Text.PlainText
                                wrapMode: Text.Wrap
                                text: channel.title
                            }
                            Plasma.Label {
                                font.weight: Font.DemiBold
                                text: channel.row.value != null ? Number(channel.row.value.toFixed(2)) + " " + channel.row.unit
                                    : channel.row.mode === "ignore" ? Messages.i18n("Ignored") : Messages.i18n("Unavailable")
                            }
                        }
                        Plasma.Label {
                            Layout.fillWidth: true
                            visible: !!text
                            text: channel.row.note || ""
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            font: Kirigami.Theme.smallFont
                        }
                        Plasma.Label {
                            Layout.fillWidth: true
                            visible: !!text
                            text: channel.row.alarm || ""
                            wrapMode: Text.Wrap
                            font.weight: Font.DemiBold
                            color: Kirigami.Theme.negativeTextColor
                        }
                        Plasma.Label {
                            visible: details.checked
                            Layout.fillWidth: true
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            font: Kirigami.Theme.smallFont
                            text: {
                                const r = channel.row;
                                const custom = r.mode === "custom";
                                return [r.device + " / " + r.label,
                                    r.low != null ? (custom ? Messages.i18n("Low warning %1", r.low + " " + r.unit) : Messages.i18n("Device minimum %1", r.low + " " + r.unit)) : "",
                                    r.high != null ? (custom ? Messages.i18n("High warning %1", r.high + " " + r.unit) : Messages.i18n("Device maximum %1", r.high + " " + r.unit)) : "",
                                    r.critical != null ? Messages.i18n("Critical %1", r.critical + " " + r.unit) : ""].filter(Boolean).join("   ·   ");
                            }
                        }
                    }
                }
            }
        }
    }
}
