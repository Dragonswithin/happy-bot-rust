// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

ColumnLayout {
    id: gauge
    required property var reading
    required property string title
    readonly property var current: reading.value
    readonly property var high: reading.high
    readonly property var critical: reading.critical
    readonly property var low: reading.low
    readonly property bool hasLimits: high != null || critical != null || low != null
    readonly property real start: Math.min(0, ...[current, low, high, critical].filter(v => v != null).map(v => Math.floor((v - 5) / 10) * 10))
    readonly property real end: Math.max(100, ...[current, low, high, critical].filter(v => v != null).map(v => Math.ceil((v + 5) / 10) * 10))
    readonly property color warningColor: "#e9b949"
    function position(v) { return Math.max(0, Math.min(1, (v - start) / (end - start))); }
    function degrees(v) { return Number(v.toFixed(2)).toLocaleString(Qt.locale(), "f", Number.isInteger(v) ? 0 : Number.isInteger(v * 10) ? 1 : 2) + " °C"; }
    spacing: Kirigami.Units.smallSpacing
    RowLayout {
        Layout.fillWidth: true
        QQC2.Label {
            Layout.fillWidth: true
            text: gauge.title
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
        }
        QQC2.Label {
            objectName: "temperatureCurrent"
            text: gauge.current != null ? Messages.i18n("Now %1", gauge.degrees(gauge.current))
                : gauge.reading.mode === "ignore" ? Messages.i18n("Ignored") : Messages.i18n("No reading")
            font.weight: Font.DemiBold
        }
    }
    Item {
        id: track
        Layout.fillWidth: true
        implicitHeight: Kirigami.Units.gridUnit * 0.85
        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: Math.max(6, track.height * 0.58)
            color: gauge.hasLimits ? "#55aa77" : Qt.alpha(Kirigami.Theme.textColor, 0.24)
            Rectangle {
                visible: gauge.low != null
                width: parent.width * gauge.position(gauge.low ?? gauge.start)
                height: parent.height
                color: gauge.warningColor
            }
            Rectangle {
                visible: gauge.high != null
                x: parent.width * gauge.position(gauge.high ?? gauge.end)
                width: parent.width - x
                height: parent.height
                color: gauge.warningColor
            }
            Rectangle {
                visible: gauge.critical != null
                x: parent.width * gauge.position(gauge.critical ?? gauge.end)
                width: parent.width - x
                height: parent.height
                color: "#db5757"
            }
        }
        Rectangle {
            objectName: "temperatureMarker"
            visible: gauge.current != null
            width: 5
            height: parent.height
            x: (parent.width - width) * gauge.position(gauge.current ?? gauge.start)
            color: Kirigami.Theme.textColor
            border.color: Kirigami.Theme.backgroundColor
            radius: 2
        }
    }
    QQC2.Label {
        objectName: "temperatureSetPoints"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        visible: gauge.hasLimits || gauge.current != null
        text: gauge.hasLimits ? [
            gauge.reading.mode === "custom" ? Messages.i18n("Custom limits") : gauge.reading.suggested ? Messages.i18n("Happy Bot starting limits") : Messages.i18n("Device limits"),
            gauge.low != null ? Messages.i18n("Low warning set point %1", gauge.degrees(gauge.low)) : "",
            gauge.high != null ? Messages.i18n("High warning set point %1", gauge.degrees(gauge.high)) : "",
            gauge.critical != null ? Messages.i18n("Critical set point %1", gauge.degrees(gauge.critical)) : ""
        ].filter(Boolean).join("    ·    ") : gauge.reading.mode === "ignore" ? Messages.i18n("Alerts off") : Messages.i18n("No temperature thresholds set")
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: gauge.reading.mode === "recommended" && gauge.reading.advisory_high != null
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        text: visible ? Messages.i18n("Early warning after one minute above %1", gauge.degrees(gauge.reading.advisory_high)) : ""
    }
    QQC2.Label {
        visible: !!gauge.reading.alarm
        text: gauge.reading.alarm || ""
        font.weight: Font.DemiBold
    }
}
