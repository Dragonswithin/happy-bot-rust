// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "messages.js" as Messages

ColumnLayout {
    id: row
    required property SensorRules rules
    required property var sensor
    required property string title
    property bool smart: false
    readonly property string sensorId: sensor.id ? (smart ? "smart:" : "") + sensor.id : ""
    readonly property bool expanded: !!sensorId && rules.expanded === sensorId
    readonly property var reading: controls.item?.preview ?? sensor
    default property alias summary: slot.data
    Layout.fillWidth: true
    spacing: 0

    // The loader finishes before the enclosing card and popup have their
    // new heights. Scroll using the final geometry, including wrapped rows.
    function revealEditor() {
        if (!row.expanded || !row.visible) return;
        row.rules.reveal(row);
        const extra = controls.item?.optionsPanel;
        if (extra?.visible) row.rules.reveal(extra);
    }
    onHeightChanged: if (expanded) Qt.callLater(revealEditor)
    Keys.onEscapePressed: event => {
        event.accepted = expanded;
        if (expanded) toggle();
    }

    function toggle() {
        if (!sensorId) return;
        header.forceActiveFocus();
        rules.expanded = expanded ? "" : sensorId;
    }

    Rectangle {
        id: header
        objectName: "sensorRow-" + row.sensorId
        Layout.fillWidth: true
        implicitHeight: Math.max(Look.touchTarget, content.implicitHeight + 2 * Kirigami.Units.smallSpacing)
        readonly property var theme: Look.controlTheme(parent, Kirigami.Theme.highlightColor)
        radius: Kirigami.Units.cornerRadius
        color: Qt.alpha(theme.accent, row.expanded ? 0.12 : hover.hovered ? 0.07 : 0)
        border.color: activeFocus ? theme.accent : "transparent"
        border.width: 2
        activeFocusOnTab: !!row.sensorId
        onActiveFocusChanged: if (activeFocus) row.rules.reveal(header)
        Accessible.role: row.sensorId ? Accessible.Button : Accessible.Grouping
        Accessible.name: row.title
        Accessible.checkable: !!row.sensorId
        Accessible.checked: row.expanded
        Accessible.description: !row.sensorId ? "" : row.expanded
            ? Messages.i18n("Hide alert settings") : Messages.i18n("Adjust alerts")
        Accessible.onPressAction: row.toggle()
        Keys.onReturnPressed: row.toggle()
        Keys.onEnterPressed: row.toggle()
        Keys.onSpacePressed: row.toggle()
        HoverHandler { id: hover; enabled: !!row.sensorId; cursorShape: Qt.PointingHandCursor }
        TapHandler { enabled: !!row.sensorId; onTapped: row.toggle() }

        RowLayout {
            id: content
            anchors.fill: parent
            anchors.margins: Kirigami.Units.smallSpacing
            ColumnLayout {
                id: slot
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
            }
            Kirigami.Icon {
                id: chevron
                visible: !!row.sensorId
                source: row.expanded ? "go-up" : "go-down"
                Layout.preferredWidth: Kirigami.Units.iconSizes.small
                Layout.preferredHeight: Layout.preferredWidth
                Accessible.ignored: true
                QQC2.Label {
                    visible: !chevron.valid
                    anchors.centerIn: parent
                    text: row.expanded ? "▴" : "▾"
                    Accessible.ignored: true
                }
            }
        }
    }

    Loader {
        id: controls
        Layout.fillWidth: true
        Layout.margins: Kirigami.Units.smallSpacing
        active: row.expanded
        visible: active
        onLoaded: Qt.callLater(row.revealEditor)
        sourceComponent: SensorAlertSettings {
            rules: row.rules
            sensorId: row.sensorId
            sensor: row.sensor
        }
    }
    QQC2.Label {
        objectName: "sensorError-" + row.sensorId
        Layout.fillWidth: true
        visible: !!text
        text: row.rules.errors[row.sensorId] || ""
        textFormat: Text.PlainText
        color: Kirigami.Theme.negativeTextColor
        wrapMode: Text.Wrap
    }
}
