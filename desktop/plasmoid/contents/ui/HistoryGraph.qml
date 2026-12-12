// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

ColumnLayout {
    id: chart
    required property string name
    required property color stroke
    required property var formatRate
    property var values: []
    property var times: []
    property string unit: "%"
    property bool expanded: true
    readonly property int count: values.length
    readonly property bool dated: count > 0 && times.length === count && times[count - 1] >= times[0]
    readonly property real scaleMinimum: unit === "°C" ? Math.min(0, ...values.filter(Number.isFinite)) : 0
    readonly property real scaleMaximum: unit === "%" ? 100 : Math.max(unit === "°C" ? 100 : 1, ...values.filter(Number.isFinite))
    property real pinned: NaN
    property bool hovering: false
    property point pinnedPointer: Qt.point(NaN, NaN)
    readonly property int selected: hovering ? nearest(pointer.mouseX / Math.max(1, plot.width))
        : Number.isFinite(pinned) ? (dated ? times.indexOf(pinned) : pinned < count ? pinned : -1) : -1
    readonly property string readout: selected < 0 ? "" : stamp(selected) + "  ·  " + format(values[selected])
    readonly property color gridColor: Qt.alpha(Kirigami.Theme.textColor, 0.18)
    spacing: Kirigami.Units.smallSpacing
    Layout.fillWidth: true
    activeFocusOnTab: expanded && count > 0
    Accessible.role: Accessible.Graphic
    Accessible.name: name
    Accessible.description: readout || (count ? format(values[count - 1]) : Messages.i18n("No readings"))
    function format(v) {
        if (!Number.isFinite(v)) return Messages.i18n("No reading");
        if (unit === "rate") return formatRate(v);
        return Number(v.toFixed(2)) + (unit === "%" ? "%" : " °C");
    }
    function stamp(i) {
        return dated ? Qt.formatTime(new Date(times[i] * 1000), "HH:mm:ss") : Messages.i18n("Sample %1", i + 1);
    }
    function fraction(i) {
        if (count === 1) return 1;
        const span = dated ? times[count - 1] - times[0] : 0;
        return span > 0 ? (times[i] - times[0]) / span : i / (count - 1);
    }
    function nearest(f) {
        let best = -1, distance = Infinity;
        for (let i = 0; i < count; i++) {
            const d = Math.abs(fraction(i) - f);
            if (d < distance) { best = i; distance = d; }
        }
        return best;
    }
    function pin(i) {
        hovering = false;
        pinnedPointer = pointer.mapToGlobal(pointer.mouseX, pointer.mouseY);
        if (count) {
            const n = Math.max(0, Math.min(count - 1, i));
            pinned = dated ? times[n] : n;
        }
    }
    Keys.onLeftPressed: pin((selected < 0 ? count - 1 : selected) - 1)
    Keys.onRightPressed: pin(selected < 0 ? count - 1 : selected + 1)
    Keys.onPressed: event => {
        if (event.key === Qt.Key_Home || event.key === Qt.Key_End) {
            pin(event.key === Qt.Key_Home ? 0 : count - 1);
            event.accepted = true;
        }
    }
    onExpandedChanged: { pinned = NaN; hovering = false; }
    RowLayout {
        visible: chart.expanded
        Layout.fillWidth: true
        QQC2.Label {
            Layout.fillWidth: true
            elide: Text.ElideRight
            text: chart.name
            font.weight: Font.DemiBold
        }
        QQC2.Label {
            text: chart.readout || (chart.count ? chart.format(chart.values[chart.count - 1]) : Messages.i18n("No readings"))
            font: Kirigami.Theme.smallFont
        }
    }
    RowLayout {
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        ColumnLayout {
            visible: chart.expanded
            Layout.fillHeight: true
            QQC2.Label { text: chart.format(chart.scaleMaximum); font: Kirigami.Theme.smallFont }
            Item { Layout.fillHeight: true }
            QQC2.Label { text: chart.format(chart.scaleMinimum); font: Kirigami.Theme.smallFont }
        }
        Canvas {
            id: plot
            objectName: "historyGraphPlot"
            Layout.fillWidth: true
            Layout.minimumWidth: 1
            Layout.preferredHeight: Kirigami.Units.gridUnit * (chart.expanded ? 5 : 1.6)
            Connections {
                target: chart
                function onValuesChanged() { plot.requestPaint(); }
                function onTimesChanged() { plot.requestPaint(); }
                function onSelectedChanged() { plot.requestPaint(); }
                function onStrokeChanged() { plot.requestPaint(); }
                function onGridColorChanged() { plot.requestPaint(); }
                function onActiveFocusChanged() { plot.requestPaint(); }
            }
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()
            onPaint: {
                const ctx = getContext("2d");
                ctx.reset();
                const x = i => 2 + chart.fraction(i) * Math.max(0, width - 4);
                const y = v => height - 2 - (v - chart.scaleMinimum) / (chart.scaleMaximum - chart.scaleMinimum) * (height - 4);
                ctx.strokeStyle = chart.gridColor;
                ctx.lineWidth = 1;
                ctx.beginPath();
                for (const line of [2, height / 2, height - 2]) { ctx.moveTo(0, line); ctx.lineTo(width, line); }
                ctx.stroke();
                ctx.strokeStyle = chart.stroke;
                ctx.fillStyle = chart.stroke;
                ctx.lineWidth = 2;
                ctx.beginPath();
                let connected = false;
                for (let i = 0; i < chart.count; i++) {
                    const v = chart.values[i];
                    if (!Number.isFinite(v)) { connected = false; continue; }
                    if (chart.dated && i && chart.times[i] - chart.times[i-1] > 5) connected = false;
                    if (connected) ctx.lineTo(x(i), y(v));
                    else { ctx.moveTo(x(i), y(v)); ctx.fillRect(x(i)-1, y(v)-1, 2, 2); }
                    connected = true;
                }
                ctx.stroke();
                const i = chart.selected;
                if (i >= 0) {
                    ctx.beginPath(); ctx.moveTo(x(i), 0); ctx.lineTo(x(i), height); ctx.lineWidth = 1; ctx.stroke();
                    if (Number.isFinite(chart.values[i])) {
                        ctx.beginPath(); ctx.arc(x(i), y(chart.values[i]), 4, 0, 2*Math.PI); ctx.fill();
                    }
                }
                if (chart.activeFocus) ctx.strokeRect(0.5, 0.5, width-1, height-1);
            }
            MouseArea {
                id: pointer
                anchors.fill: parent
                hoverEnabled: true
                acceptedButtons: chart.expanded ? Qt.LeftButton : Qt.NoButton
                onPositionChanged: mouse => {
                    if (pressed) chart.pin(chart.nearest(mouse.x / width));
                    else {
                        const pos = pointer.mapToGlobal(mouse.x, mouse.y);
                        if (pos.x !== chart.pinnedPointer.x || pos.y !== chart.pinnedPointer.y)
                            chart.hovering = true;
                    }
                }
                onEntered: if (!Number.isFinite(chart.pinned)) chart.hovering = true
                onExited: chart.hovering = false
                onPressed: mouse => {
                    chart.forceActiveFocus(Qt.MouseFocusReason);
                    chart.pin(chart.nearest(mouse.x / width));
                }
                AssistantToolTip {
                    visible: !chart.expanded && chart.hovering && chart.selected >= 0
                    text: chart.readout
                }
            }
        }
    }
    RowLayout {
        visible: chart.expanded && chart.count > 0
        Layout.fillWidth: true
        QQC2.Label { text: chart.stamp(0); font: Kirigami.Theme.smallFont }
        Item { Layout.fillWidth: true }
        QQC2.Label { text: chart.stamp(chart.count - 1); font: Kirigami.Theme.smallFont }
    }
}
