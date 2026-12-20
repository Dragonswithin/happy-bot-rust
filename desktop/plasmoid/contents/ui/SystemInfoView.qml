/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3

/**
 * System info: what the computer is doing, live, so System Monitor is rarely needed. ResultsView.qml
 * shows it while `session.showingSystem` is true (the start screen's optional "System info" button).
 *
 * The overview shows summary cards. Opening a card reveals its readings and charts.
 * Processor and Memory details show a sortable list of programs and let users stop
 * their own programs after confirming.
 *
 * Data comes from the daemon: `GET /system/overview` every
 * `overviewMs` while visible and `GET /system/programs` every `programsMs` in Processor or Memory details; the
 * graphs' history is kept by the daemon, so it is there as soon as the view opens. Sizes are shown
 * in powers of 1024 with GB/MB, speeds per second. The view keeps only the latest replies.
 */
ColumnLayout {
    id: view
    property color accent: Kirigami.Theme.highlightColor

    required property var session
    property var info: null
    readonly property bool savingAlerts: alerts.pending.length > 0
    property bool refreshing: false
    property var programs: []
    signal revealCardRequested(Item card)
    property string detailSection: ""
    readonly property bool overviewDetail: ["hardware", "os", "uptime"].includes(detailSection)
    readonly property bool programsVisible: detailSection === "cpu" || detailSection === "memory"
    property string sort: "cpu"
    property bool sortDescending: true
    property int programRequest: 0
    readonly property real userColumnWidth: Kirigami.Units.gridUnit * 4
    readonly property real cpuColumnWidth: Kirigami.Units.gridUnit * 3
    readonly property real memoryColumnWidth: Kirigami.Units.gridUnit * 4
    property int confirmPid: -1
    property string message: ""
    readonly property int overviewMs: 1000
    readonly property int programsMs: 2000

    spacing: Kirigami.Units.largeSpacing

    SensorRules {
        id: alerts
        session: view.session
        driveCount: drivesCard.drives.length
        onReveal: item => view.revealCardRequested(item)
        onRefreshRequested: view.refresh()
    }
    onDetailSectionChanged: alerts.expanded = ""

    function openDetails(section) {
        if (section === "cpu" || section === "memory") {
            view.sort = section;
            view.sortDescending = true;
        }
        view.forceActiveFocus();
        view.detailSection = section;
    }

    function back() {
        if (!view.detailSection)
            return false;
        view.detailSection = "";
        view.confirmPid = -1;
        view.message = "";
        view.programRequest++;
        view.programs = [];
        return true;
    }

    onVisibleChanged: if (!visible) back()

    function size(bytes) {
        if (bytes === null || bytes === undefined) {
            return "–";
        }
        const units = ["B", "KB", "MB", "GB", "TB"];
        let value = bytes, unit = 0;
        while (value >= 1024 && unit < units.length - 1) {
            value /= 1024;
            unit += 1;
        }
        return (value >= 100 || unit === 0 ? Math.round(value) : value.toFixed(1)) + " " + units[unit];
    }

    function rate(bytes) {
        return bytes === null || bytes === undefined ? "–" : Messages.i18n("%1/s", view.size(bytes));
    }

    function percent(value) {
        return value === null || value === undefined ? "–" : Math.round(value) + "%";
    }

    function degrees(value) {
        return value === null || value === undefined ? "" : Math.round(value) + " °C";
    }

    function uptime(seconds) {
        if (!seconds) {
            return "";
        }
        const days = Math.floor(seconds / 86400), hours = Math.floor(seconds % 86400 / 3600);
        return days > 0 ? Messages.i18np("%1 day", "%1 days", days) + ", " + Messages.i18np("%1 hour", "%1 hours", hours)
                        : Messages.i18np("%1 hour", "%1 hours", hours) + ", " + Messages.i18np("%1 minute", "%1 minutes", Math.floor(seconds % 3600 / 60));
    }

    function refresh() {
        if (view.refreshing) return;
        view.refreshing = true;
        view.session.request("GET", "/system/overview", null, data => {
            view.refreshing = false;
            // Index-based delegates keep focus through ordinary samples.
            // Apply readings by ID while typing or dragging. Defer layout
            // changes so a newly enumerated row can't destroy the active
            // editor or take another sensor's edit. A pointer drag need
            // not have keyboard focus.
            const input = view.Window.window?.activeFocusItem;
            if (alerts.expanded && (alerts.pressedSlider || (input instanceof SensorField && input.editing))) {
                for (const group of ["sensors", "drives"]) {
                    const previous = view.info.health?.[group] || [];
                    const incoming = new Map((data.health?.[group] || []).map(row => [row.id, row]));
                    if (!previous.every(row => incoming.has(row.id))) return;
                    if (data.health) data.health[group] = previous.map(row => incoming.get(row.id));
                }
            }
            view.info = data;
        }, data => view.refreshing = false);
    }

    function refreshPrograms() {
        if (!view.programsVisible)
            return;
        const request = ++view.programRequest;
        const order = view.sortDescending ? "desc" : "asc";
        view.session.request("GET", "/system/programs?sort=" + view.sort + "&order=" + order, null, data => {
            if (view.programsVisible && view.programRequest === request)
                view.programs = data.programs || [];
        }, () => {});
    }

    function sortPrograms(column) {
        view.sortDescending = view.sort === column ? !view.sortDescending : column !== "user";
        view.sort = column;
        view.refreshPrograms();
    }

    function stop(program) {
        view.confirmPid = -1;
        view.session.request("POST", "/system/stop", { pid: program.pid, started: program.started }, data => {
            view.message = data.message || "";
            view.refreshPrograms();
        }, data => view.message = data.error || Messages.i18n("It could not be stopped."));
    }

    Timer {
        interval: view.overviewMs
        repeat: true
        triggeredOnStart: true
        running: view.visible
        onTriggered: view.refresh()
    }

    Timer {
        interval: view.programsMs
        repeat: true
        triggeredOnStart: true
        running: view.visible && view.programsVisible
        onTriggered: view.refreshPrograms()
    }

    // One reading: a heading, its main value, a detail line, and optionally a graph or a bar.
    component Card: Rectangle {
        id: card
        required property string section
        property bool available: true
        objectName: "systemCard-" + section
        readonly property bool expanded: view.detailSection === section
        property string title: ""
        property string overviewIcon: ""
        property string overviewIconFallback: "preferences-system"
        readonly property bool iconSummary: overviewIcon.length > 0 && !expanded
        property string value: ""
        property string detail: ""
        property var graph: null
        property string graphUnit: "%"
        property Component detailContent
        property real uptimeFraction: -1
        property real bar: -1  // 0..1 to draw a bar
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        Layout.preferredHeight: expanded ? implicitHeight : Math.max(width, implicitHeight)
        implicitHeight: (iconSummary ? iconColumn.implicitHeight : column.implicitHeight)
            + Kirigami.Units.largeSpacing * 2
        radius: Kirigami.Units.cornerRadius * 2
        visible: available && (!view.detailSection || expanded)
        color: Qt.alpha(hover.hovered && !expanded ? view.accent : Kirigami.Theme.textColor,
                        hover.hovered && !expanded ? 0.14 : 0.04)
        border.color: activeFocus ? view.accent : Qt.alpha(Kirigami.Theme.textColor, 0.12)
        activeFocusOnTab: !expanded
        onActiveFocusChanged: if (activeFocus && !expanded) view.revealCardRequested(card)
        Accessible.role: expanded ? Accessible.Grouping : Accessible.Button
        Accessible.name: card.title
        Accessible.description: card.iconSummary ? "" : card.value
        Accessible.onPressAction: if (!expanded) view.openDetails(section)
        Keys.onReturnPressed: if (!expanded) view.openDetails(section)
        Keys.onEnterPressed: if (!expanded) view.openDetails(section)
        Keys.onSpacePressed: if (!expanded) view.openDetails(section)
        HoverHandler { id: hover; cursorShape: card.expanded ? Qt.ArrowCursor : Qt.PointingHandCursor }
        TapHandler { enabled: !card.expanded; onTapped: view.openDetails(card.section) }

        ColumnLayout {
            id: iconColumn
            anchors.centerIn: parent
            width: Math.max(0, parent.width - Kirigami.Units.smallSpacing * 2)
            visible: card.iconSummary
            spacing: Kirigami.Units.smallSpacing

            Kirigami.Icon {
                objectName: "systemIcon-" + card.section
                Layout.alignment: Qt.AlignHCenter
                Layout.preferredWidth: Math.min(iconColumn.width, Kirigami.Units.iconSizes.huge)
                Layout.preferredHeight: Layout.preferredWidth
                source: card.overviewIcon
                fallback: card.overviewIconFallback
                Accessible.ignored: true
            }

            PlasmaComponents3.Label {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: card.title
                font: Kirigami.Theme.smallFont
                wrapMode: Text.Wrap
                Accessible.ignored: true
            }
        }

        ColumnLayout {
            id: column
            visible: !card.iconSummary
            anchors.fill: parent
            anchors.margins: Kirigami.Units.largeSpacing
            spacing: Kirigami.Units.smallSpacing

            RowLayout {
                Layout.fillWidth: true
                PlasmaComponents3.Label {
                    objectName: "systemTitle-" + card.section
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    text: card.title
                    font: Kirigami.Theme.smallFont
                    elide: Text.ElideRight  // a long name ("Network (enp191s0)") stops before the arrow
                    opacity: 0.75
                }
                Kirigami.Icon {
                    visible: !card.expanded
                    source: "go-next"
                    Layout.preferredWidth: Kirigami.Units.iconSizes.small
                    Layout.preferredHeight: Layout.preferredWidth
                    Accessible.ignored: true
                }
            }
            PlasmaComponents3.Label {
                objectName: "systemValue-" + card.section
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                text: card.value
                font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.3
                font.weight: Font.DemiBold
                // A small card shrinks a long value ("63.3 GB of 94.0 GB") to fit before eliding it.
                fontSizeMode: card.expanded ? Text.FixedSize : Text.HorizontalFit
                // Plasma can report the small font larger than the application font.
                minimumPointSize: Math.max(7, Math.min(Kirigami.Theme.smallFont.pointSize,
                                                        Kirigami.Theme.defaultFont.pointSize * 0.82))
                elide: card.expanded ? Text.ElideNone : Text.ElideRight
                wrapMode: card.expanded ? Text.Wrap : Text.NoWrap
            }
            PlasmaComponents3.Label {
                Layout.fillWidth: true
                visible: card.expanded && card.detail.length > 0
                text: card.detail
                font: Kirigami.Theme.smallFont
                opacity: 0.75
                wrapMode: Text.Wrap
            }
            ThemedControls.ProgressBar {
                Layout.fillWidth: true
                visible: card.expanded && card.bar >= 0
                from: 0
                to: 1
                value: Math.max(0, card.bar)
            }
            HistoryGraph {
                formatRate: view.rate
                stroke: view.accent
                objectName: "systemGraph-" + card.section
                visible: card.graph !== null
                values: card.graph || []
                expanded: card.expanded
                name: card.section === "temperatures" ? Messages.i18n("CPU temperature") : card.section === "network" ? Messages.i18n("Download")
                    : card.section === "drives" ? Messages.i18n("All mounted devices") : card.title
                unit: card.graphUnit
                times: (card.section.startsWith("gpu-") || card.section === "drives"
                    ? view.info?.history?.hardware_times : view.info?.history?.times) || []
            }
            Loader {
                Layout.fillWidth: true
                active: card.expanded && card.detailContent !== null
                visible: active
                sourceComponent: card.detailContent
            }
            ColumnLayout {
                visible: card.uptimeFraction >= 0
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
                Accessible.name: Messages.i18n("Time online in the last 24 hours")
                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: Kirigami.Units.smallSpacing * 2
                    radius: height / 2
                    color: Qt.alpha(Kirigami.Theme.textColor, 0.12)
                    Rectangle {
                        anchors.right: parent.right
                        width: Math.max(0, card.uptimeFraction) * parent.width
                        height: parent.height
                        radius: parent.radius
                        color: view.accent
                    }
                }
                PlasmaComponents3.Label {
                    text: Messages.i18n("Last 24 hours")
                    font: Kirigami.Theme.smallFont
                    opacity: 0.75
                }
            }

        }
    }

    PlasmaComponents3.Label {
        visible: view.info === null
        text: Messages.i18n("Reading the system…")
        opacity: 0.7
    }

    component CardGrid: GridLayout {
        Layout.fillWidth: true
        columns: view.detailSection ? 1 : Math.max(1, Math.min(4,
            Math.floor((width + columnSpacing) / (Kirigami.Units.gridUnit * 6.5 + columnSpacing))))
        uniformCellWidths: true
        columnSpacing: Kirigami.Units.smallSpacing
        rowSpacing: Kirigami.Units.smallSpacing
    }

    Kirigami.Heading {
        visible: view.info !== null && !view.detailSection
        level: 4
        text: Messages.i18n("Live activity")
    }

    CardGrid {
        visible: view.info !== null && !view.overviewDetail

        Card {
            section: "cpu"
            title: Messages.i18n("Processor")
            value: view.info ? view.percent(view.info.cpu.percent) : ""
            detail: view.info ? [view.info.cpu.model || "", view.degrees(view.info.cpu.temp_c),
                                 Messages.i18np("%1 core", "%1 cores", view.info.cpu.cores),
                                 view.info.cpu.load.length ? Messages.i18n("load %1", view.info.cpu.load.map(v => v.toFixed(1)).join(" ")) : ""]
                                .filter(part => part.length > 0).join(" · ") : ""
            graph: view.info ? view.info.history.cpu : null
        }

        Card {
            section: "memory"
            title: Messages.i18n("Memory")
            value: view.info ? (expanded
                ? Messages.i18n("%1 of %2 system RAM used", view.size(view.info.memory.used), view.size(view.info.memory.total))
                : Messages.i18n("%1 of %2", view.size(view.info.memory.used), view.size(view.info.memory.total))) : ""
            detail: view.info ? [
                Messages.i18n("System RAM available: %1", view.size(view.info.memory.total - view.info.memory.used)),
                view.info.memory.swap_total > 0
                    ? Messages.i18n("Swap: %1 of %2", view.size(view.info.memory.swap_used), view.size(view.info.memory.swap_total)) : ""
            ].filter(Boolean).join("\n") : ""
            bar: view.info?.memory?.total > 0 ? view.info.memory.used / view.info.memory.total : -1
            graph: view.info ? view.info.history.memory : null
        }

        Repeater {
            model: view.info?.gpus?.length || 0

            Card {
                required property int index
                readonly property var modelData: view.info?.gpus?.[index] || {}
                section: "gpu-" + index
                title: view.info.gpus.length > 1 ? Messages.i18n("Graphics %1", index + 1) : Messages.i18n("Graphics")
                value: view.percent(modelData.busy_percent)
                graph: view.info?.history?.gpu?.[modelData.id] ?? null
                detail: [modelData.name, view.degrees(modelData.temp_c),
                         modelData.memory_total ? Messages.i18n("memory %1 of %2", view.size(modelData.memory_used), view.size(modelData.memory_total)) : "",
                         modelData.shared_total ? Messages.i18n("shared %1 of %2", view.size(modelData.shared_used), view.size(modelData.shared_total)) : ""]
                        .filter(part => part.length > 0).join(" · ")
            }
        }

        Card {
            section: "network"
            title: view.info && view.info.network.interface ? Messages.i18n("Network (%1)", view.info.network.interface) : Messages.i18n("Network")
            value: view.info ? (expanded
                ? Messages.i18n("Download: %1", view.rate(view.info.network.receive_bps))
                : "↓ " + view.rate(view.info.network.receive_bps)) : ""
            graph: view.info ? view.info.history.receive : null
            graphUnit: "rate"
            detailContent: ColumnLayout {
                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: Messages.i18n("Upload: %1", view.rate(view.info?.network?.send_bps))
                    font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.3
                    font.weight: Font.DemiBold
                    wrapMode: Text.Wrap
                }

                HistoryGraph {
                    formatRate: view.rate
                    stroke: view.accent
                    objectName: "systemGraph-network-upload"
                    values: view.info?.history?.send ?? []
                    unit: "rate"
                    name: Messages.i18n("Upload")
                    times: view.info?.history?.times || []
                }
            }
        }

        Card {
            section: "battery"
            available: !!(view.info && view.info.battery)
            title: Messages.i18n("Battery")
            value: view.info && view.info.battery ? view.info.battery.percent + "%" : ""
            detail: view.info && view.info.battery
                ? [view.info.battery.status, view.info.battery.hours_left ? Messages.i18n("%1 h left", view.info.battery.hours_left) : ""]
                  .filter(part => part.length > 0).join(" · ") : ""
            bar: view.info && view.info.battery ? view.info.battery.percent / 100 : -1
        }
        Card {
            id: drivesCard
            section: "drives"
            title: Messages.i18n("Drives")
            readonly property var drives: view.info?.health?.drives ?? []
            readonly property int warnings: drives.filter(d => Object.keys(d.issues || {}).length > 0).length
            value: !expanded && warnings ? Messages.i18np("%1 drive warning", "%1 drive warnings", warnings)
                : view.rate(graph?.length ? graph[graph.length - 1] : null)
            graph: view.info?.history?.disk ?? null
            graphUnit: "rate"
            detail: Messages.i18n("Read and write throughput")
        }

        Card {
            id: temperatureCard
            section: "temperatures"
            title: Messages.i18n("Temperatures")
            readonly property var channels: (view.info?.health?.sensors ?? []).filter(row => row.unit === "°C")
            readonly property var driveTemps: (view.info?.health?.drives ?? []).filter(d => d.temp != null)
            available: channels.length > 0 || driveTemps.length > 0 || view.info?.cpu?.temp_c != null || !!view.info?.gpus?.some(g => g.temp_c != null)
            value: channels.length ? Messages.i18np("%1 sensor", "%1 sensors", rows.length) : view.degrees(view.info?.cpu?.temp_c)
                   || view.degrees(driveTemps[0]?.temp ?? view.info?.gpus?.find(g => g.temp_c != null)?.temp_c)
            readonly property var rows: {
                const rows = channels.slice();
                if (!channels.length && view.info?.cpu?.temp_c != null)
                    rows.push({device:Messages.i18n("Processor"), label:Messages.i18n("Processor temperature"), value:view.info.cpu.temp_c, high:view.info.cpu.high_c});
                for (const gpu of view.info?.gpus || []) {
                    if (gpu.temp_c != null) rows.push({device:gpu.name, label:Messages.i18n("GPU reported (read-only)"), value:gpu.temp_c});
                }
                for (const d of driveTemps) {
                    if (!channels.some(c => c.id && c.id === d.temperature_id))
                        rows.push({device:d.label, label:Messages.i18n("Drive temperature"), value:d.temp, high:d.high, critical:d.critical});
                }
                return rows.sort((a,b) => String(a.device || "").localeCompare(String(b.device || "")));
            }
            // Bind delegates by index so the live refresh moves the markers in place.
            detailContent: ColumnLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.largeSpacing
                Repeater {
                    model: temperatureCard.rows.length
                    ColumnLayout {
                        id: channel
                        required property int index
                        readonly property var row: temperatureCard.rows[index] || {}
                        Layout.fillWidth: true
                        Kirigami.Heading {
                            level: 4
                            visible: channel.index === 0 || channel.row.device !== temperatureCard.rows[channel.index - 1]?.device
                            text: channel.row.device || ""
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                        }
                        SensorRow {
                            id: temperature
                            rules: alerts
                            sensor: channel.row
                            title: channel.row.display_name || channel.row.label || ""
                            TemperatureGauge {
                                Layout.fillWidth: true
                                reading: temperature.reading
                                title: temperature.title
                            }
                        }
                    }
                }
            }
            graphUnit: "°C"
            graph: view.info?.cpu?.temp_c != null ? view.info.history.temp ?? null : null
        }
        Card {
            id: otherSensors
            section: "sensors"
            title: Messages.i18n("Other sensors")
            readonly property var channels: (view.info?.health?.sensors ?? []).filter(row => row.unit !== "°C")
                .sort((a,b) => String(a.device || "").localeCompare(String(b.device || "")))
            available: channels.length > 0
            value: Messages.i18np("%1 reading", "%1 readings", channels.length)
            detailContent: SensorReadings {
                channels: otherSensors.channels
                accent: view.accent
                rules: alerts
            }
        }

    }

    Kirigami.Heading {
        visible: view.info !== null && !view.detailSection
        level: 4
        text: Messages.i18n("System overview")
    }

    CardGrid {
        visible: view.info !== null && (!view.detailSection || view.overviewDetail)

        Card {
            section: "hardware"
            title: Messages.i18n("Hardware")
            overviewIcon: "cpu"
            overviewIconFallback: "computer"
            readonly property var inventory: view.info?.hardware
            value: [inventory?.manufacturer, inventory?.model].filter(Boolean).join(" ")
                || view.info?.cpu?.model || Messages.i18n("Hardware details")
            detail: view.info ? [view.info.cpu.model
                                     ? Messages.i18n("Processor: %1 (%2 logical CPUs)", view.info.cpu.model, view.info.cpu.cores)
                                     : Messages.i18n("Logical CPUs: %1", view.info.cpu.cores),
                                 Messages.i18n("System memory: %1", view.size(view.info.memory.total)),
                                 ...Array.from(new Set([...(inventory?.graphics ?? []), ...view.info.gpus.map(gpu => gpu.name)]))
                                    .map(name => Messages.i18n("Graphics: %1", name)),
                                 inventory?.board ? Messages.i18n("Motherboard: %1", inventory.board) : "",
                                 inventory?.firmware ? Messages.i18n("Firmware version: %1", inventory.firmware) : ""]
                               .filter(Boolean).join("\n") : ""
        }

        Card {
            section: "os"
            title: Messages.i18n("Operating system")
            overviewIcon: view.info?.os?.logo || overviewIconFallback
            available: !!view.info?.os
            value: view.info?.os?.name ?? ""
            detail: view.info?.os ? [view.info.os.version ? Messages.i18n("Version: %1", view.info.os.version) : "",
                                     Messages.i18n("Kernel: %1", view.info.os.kernel),
                                     Messages.i18n("Architecture: %1", view.info.os.architecture),
                                     view.info.os.desktop ? Messages.i18n("Desktop: %1", view.info.os.desktop) : "",
                                     view.info.os.session ? Messages.i18n("Session: %1", view.info.os.session) : ""]
                                   .filter(label => label.length > 0).join("\n") : ""
        }

        Card {
            section: "uptime"
            available: !!view.info?.uptime_seconds
            title: Messages.i18n("Uptime")
            uptimeFraction: view.info?.uptime_seconds ? Math.min(1, view.info.uptime_seconds / 86400) : -1
            value: view.info ? view.uptime(view.info.uptime_seconds) : ""
            detail: {
                if (!view.info?.uptime_seconds)
                    return "";
                const started = new Date(Date.now() - view.info.uptime_seconds * 1000);
                const reasons = {
                    reboot: Messages.i18n("Orderly reboot"),
                    poweroff: Messages.i18n("Powered on after an orderly shutdown"),
                    kernel_panic: Messages.i18n("Kernel panic recorded before this boot")
                };
                const reason = reasons[view.info.last_restart] ?? Messages.i18n("Unknown from the available system journal");
                return Messages.i18n("Started %1", started.toLocaleString(Qt.locale(), Locale.ShortFormat))
                    + "\n" + Messages.i18n("Last restart: %1", reason);
            }
        }
    }

    Kirigami.Heading {
        visible: view.detailSection === "hardware" && (view.info?.hardware?.drives?.length ?? 0) > 0
        level: 5
        text: Messages.i18n("Physical drives")
    }

    Repeater {
        model: view.detailSection === "hardware" ? view.info?.hardware?.drives ?? [] : []

        ColumnLayout {
            required property var modelData
            Layout.fillWidth: true
            spacing: 2

            PlasmaComponents3.Label {
                Layout.fillWidth: true
                text: modelData.model || modelData.device
                wrapMode: Text.Wrap
            }

            PlasmaComponents3.Label {
                Layout.fillWidth: true
                text: [modelData.model ? modelData.device : "", view.size(modelData.total),
                       modelData.rotational === 1 ? Messages.i18n("Rotational") :
                       modelData.rotational === 0 ? Messages.i18n("Non-rotational") : ""].filter(Boolean).join(" · ")
                font: Kirigami.Theme.smallFont
                opacity: 0.75
                wrapMode: Text.Wrap
            }
        }
    }

    Kirigami.Heading {
        visible: (view.detailSection === "hardware" || view.detailSection === "drives")
            && (view.info?.disks?.length ?? 0) > 0
        level: 5
        text: view.detailSection === "hardware" ? Messages.i18n("Mounted storage") : Messages.i18n("Activity by device")
        opacity: 0.7
    }

    Repeater {
        model: view.detailSection === "hardware" ? view.info?.disks?.length || 0 : 0
        ColumnLayout {
            required property int index
            readonly property var volume: view.info?.disks?.[index] || {}
            Layout.fillWidth: true
            RowLayout {
                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: [volume.mount, volume.device, volume.filesystem].filter(Boolean).join(" · ")
                    elide: Text.ElideMiddle
                }
                PlasmaComponents3.Label {
                    text: Messages.i18n("%1 free of %2", view.size(volume.total - volume.used), view.size(volume.total))
                    font: Kirigami.Theme.smallFont
                }
            }
            ThemedControls.ProgressBar {
                Layout.fillWidth: true
                from: 0
                to: Math.max(1, volume.total || 0)
                value: volume.used || 0
            }
        }
    }

    Repeater {
        model: view.detailSection === "drives" ? view.info?.disks?.length || 0 : 0
        Rectangle {
            id: disk
            required property int index
            readonly property var volume: view.info?.disks?.[index] || {}
            readonly property string device: volume.device || ""
            readonly property var activity: view.info?.history?.disk_by_device?.[device]
            readonly property string title: volume.label || (volume.mount === "/" ? Messages.i18n("System drive") : volume.mount) || device
            objectName: "diskActivityCard-" + device
            Layout.fillWidth: true
            implicitHeight: diskContent.implicitHeight + Kirigami.Units.largeSpacing * 2
            radius: Kirigami.Units.cornerRadius * 2
            color: Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(view.accent, 0.04))
            border.color: Qt.alpha(Kirigami.Theme.textColor, 0.22)

            ColumnLayout {
                id: diskContent
                anchors.fill: parent
                anchors.margins: Kirigami.Units.largeSpacing
                RowLayout {
                    Layout.fillWidth: true
                    Kirigami.Icon {
                        Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                        Layout.preferredHeight: Layout.preferredWidth
                        source: "drive-harddisk"
                        Accessible.ignored: true
                    }
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 0
                        Kirigami.Heading {
                            level: 3
                            Layout.fillWidth: true
                            textFormat: Text.PlainText
                            wrapMode: Text.WrapAnywhere
                            text: disk.title
                        }
                        PlasmaComponents3.Label {
                            Layout.fillWidth: true
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            text: [disk.volume.raid?.toUpperCase() || disk.volume.model,
                                   disk.volume.mount !== disk.title ? disk.volume.mount : "", disk.device].filter(Boolean).join("  ·  ")
                        }
                    }
                }
                Kirigami.Separator { Layout.fillWidth: true }
                HistoryGraph {
                    id: deviceGraph
                    objectName: "diskActivityGraph-" + disk.device
                    visible: !!disk.activity
                    formatRate: view.rate
                    stroke: view.accent
                    values: disk.activity || []
                    unit: "rate"
                    name: Messages.i18n("Read + write")
                    Accessible.name: disk.title + " · " + name
                    times: view.info?.history?.hardware_times || []
                }
                PlasmaComponents3.Label {
                    visible: !disk.activity
                    text: Messages.i18n("Activity readings unavailable")
                }
            }
            onDeviceChanged: if (deviceGraph) deviceGraph.pinned = NaN
        }
    }

    Loader {
        Layout.fillWidth: true
        active: drivesCard.expanded
        visible: active
        sourceComponent: ColumnLayout {
            objectName: "driveHealthSection"
            spacing: Kirigami.Units.largeSpacing
            Kirigami.Heading {
                level: 4
                text: Messages.i18n("Drive health")
            }
            PlasmaComponents3.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: drivesCard.drives.length ? Messages.i18n("SMART available on %1 of %2", drivesCard.drives.filter(d => d.known).length, drivesCard.drives.length)
                    : view.info?.health?.sampled ? Messages.i18n("No drive health data") : Messages.i18n("Checking…")
            }
            SmartAccess {
                Layout.fillWidth: true
                drives: drivesCard.drives
                client: view.session
                onChanged: view.refresh()
            }
            Repeater {
                model: drivesCard.drives.length
                ColumnLayout {
                    id: diskHealth
                    required property int index
                    readonly property var drive: drivesCard.drives[index] || {}
                    readonly property var sensor: (view.info?.health?.sensors || []).find(s => s.id && s.id === drive.temperature_id)
                    Layout.fillWidth: true
                    Kirigami.Separator { Layout.fillWidth: true }
                    Kirigami.Heading {
                        level: 4
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        text: diskHealth.drive.label || ""
                    }
                    SensorRow {
                        id: smartRow
                        rules: alerts
                        smart: true
                        sensor: diskHealth.drive
                        title: Messages.i18n("%1 SMART alerts", diskHealth.drive.label || "")
                        PlasmaComponents3.Label {
                            objectName: "driveHealthStatus"
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            text: {
                                const d = diskHealth.drive;
                                const issues = Object.entries(d.issues || {}).map(([name, count]) => name + " (" + count + ")");
                                return issues.length ? issues.join(", ") : d.known ? Messages.i18n("No reported SMART warning")
                                    : d.access_note || (d.can_grant ? Messages.i18n("Permission needed") : Messages.i18n("SMART unavailable"));
                            }
                        }
                    }
                    SensorRow {
                        id: driveTemp
                        rules: alerts
                        sensor: diskHealth.sensor || {value:diskHealth.drive.temp, high:diskHealth.drive.high, critical:diskHealth.drive.critical}
                        title: diskHealth.sensor?.display_name || Messages.i18n("Drive temperature")
                        TemperatureGauge {
                            Layout.fillWidth: true
                            reading: driveTemp.reading
                            title: driveTemp.title
                        }
                    }
                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: text.length > 0
                        wrapMode: Text.Wrap
                        font: Kirigami.Theme.smallFont
                        text: [diskHealth.drive.error_entries != null ? Messages.i18n("Error log entries: %1", diskHealth.drive.error_entries) : "",
                               diskHealth.drive.updated ? Messages.i18n("SMART report %1", new Date(diskHealth.drive.updated * 1000).toLocaleString(Qt.locale(), Locale.ShortFormat)) : ""].filter(Boolean).join("    ·    ")
                    }
                }
            }
        }
    }

    component MemoryUsage: ColumnLayout {
        id: usage
        required property string label
        required property var used
        required property var total
        required property string totalLabel
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing

        PlasmaComponents3.Label {
            Layout.fillWidth: true
            text: usage.label
            wrapMode: Text.Wrap
        }

        PlasmaComponents3.Label {
            Layout.fillWidth: true
            text: Messages.i18n("%1 used · %2", view.size(usage.used), usage.totalLabel)
            font: Kirigami.Theme.smallFont
            wrapMode: Text.Wrap
        }

        ThemedControls.ProgressBar {
            Layout.fillWidth: true
            from: 0
            to: Math.max(1, usage.total ?? 0)
            value: Math.min(usage.used ?? 0, usage.total ?? 0)
            Accessible.name: usage.label
        }
    }

    Repeater {
        model: view.detailSection === "memory" ? (view.info?.gpus ?? []).filter(gpu =>
            (gpu.memory_total > 0 && gpu.memory_used != null)
            || (gpu.shared_total > 0 && gpu.shared_used != null)) : []

        ColumnLayout {
            id: gpuMemory
            required property var modelData
            Layout.fillWidth: true

            Kirigami.Heading {
                Layout.fillWidth: true
                level: 5
                text: Messages.i18n("GPU memory · %1", gpuMemory.modelData.name)
                wrapMode: Text.Wrap
            }

            MemoryUsage {
                objectName: "memoryVram"
                visible: total > 0 && used != null
                label: Messages.i18n("Graphics memory (VRAM)")
                used: gpuMemory.modelData.memory_used
                total: gpuMemory.modelData.memory_total
                totalLabel: Messages.i18n("%1 total", view.size(total))
            }

            MemoryUsage {
                objectName: "memorySharedGpu"
                visible: total > 0 && used != null
                label: Messages.i18n("System RAM used by the GPU")
                used: gpuMemory.modelData.shared_used
                total: gpuMemory.modelData.shared_total
                totalLabel: Messages.i18n("%1 driver limit", view.size(total))
            }

            PlasmaComponents3.Label {
                Layout.fillWidth: true
                visible: gpuMemory.modelData.shared_total > 0 && gpuMemory.modelData.shared_used != null
                text: Messages.i18n("This usage is part of system RAM.")
                font: Kirigami.Theme.smallFont
                opacity: 0.75
                wrapMode: Text.Wrap
            }
        }
    }

    RowLayout {
        visible: view.programsVisible
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.largeSpacing
        spacing: Kirigami.Units.smallSpacing

        Kirigami.Heading {
            Layout.fillWidth: true
            level: 5
            text: Messages.i18n("Programs")
            opacity: 0.7
        }

        Repeater {
            model: [
                { key: "user", label: Messages.i18n("User"), width: view.userColumnWidth },
                { key: "cpu", label: Messages.i18n("CPU"), width: view.cpuColumnWidth },
                { key: "memory", label: Messages.i18n("Memory"), width: view.memoryColumnWidth }
            ]

            ThemedControls.ToolButton {
                required property var modelData
                readonly property bool sorted: view.sort === modelData.key
                objectName: "systemSort-" + modelData.key
                Layout.preferredWidth: modelData.width
                text: !sorted ? modelData.label : (view.sortDescending
                    ? Messages.i18n("%1 ↓", modelData.label) : Messages.i18n("%1 ↑", modelData.label))
                Accessible.name: !sorted ? Messages.i18n("Sort by %1", modelData.label)
                    : (view.sortDescending ? Messages.i18n("%1, descending", modelData.label)
                                           : Messages.i18n("%1, ascending", modelData.label))
                onClicked: view.sortPrograms(modelData.key)
            }
        }

        Item { Layout.preferredWidth: Kirigami.Units.gridUnit * 2 }
    }

    ClosableMessage {
        objectName: "programsMessage"
        Layout.fillWidth: true
        message: view.message
        shown: view.programsVisible && view.message.length > 0
        onDismissed: view.message = ""
    }

    Repeater {
        model: view.programsVisible ? view.programs : []

        ColumnLayout {
            id: program
            required property var modelData
            Layout.fillWidth: true
            spacing: 0

            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: program.modelData.name
                    elide: Text.ElideRight
                    opacity: program.modelData.mine ? 1 : 0.7
                }
                PlasmaComponents3.Label {
                    Layout.preferredWidth: view.userColumnWidth
                    text: program.modelData.user
                    horizontalAlignment: Text.AlignHCenter
                    elide: Text.ElideRight
                    font: Kirigami.Theme.smallFont
                }
                PlasmaComponents3.Label {
                    Layout.preferredWidth: view.cpuColumnWidth
                    horizontalAlignment: Text.AlignRight
                    text: program.modelData.cpu_percent.toFixed(1) + "%"
                    font: Kirigami.Theme.smallFont
                }
                PlasmaComponents3.Label {
                    Layout.preferredWidth: view.memoryColumnWidth
                    horizontalAlignment: Text.AlignRight
                    text: view.size(program.modelData.memory)
                    font: Kirigami.Theme.smallFont
                }
                ThemedControls.ToolButton {
                    Layout.preferredWidth: Kirigami.Units.gridUnit * 2
                    icon.name: "process-stop"
                    enabled: program.modelData.mine && !program.modelData.protected
                    opacity: enabled ? 1 : 0
                    AssistantToolTip {
                        accent: view.accent
                        text: Messages.i18n("Stop %1", program.modelData.name)
                        visible: parent.hovered
                    }
                    Accessible.name: Messages.i18n("Stop %1", program.modelData.name)
                    onClicked: view.confirmPid = program.modelData.pid
                }
            }

            RowLayout {
                visible: view.confirmPid === program.modelData.pid
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: Messages.i18n("Stop %1? Unsaved work in it is lost.", program.modelData.name)
                }
                ThemedControls.Button {
                    text: Messages.i18n("Stop")
                    icon.name: "process-stop"
                    onClicked: view.stop(program.modelData)
                }
                ThemedControls.Button {
                    text: Messages.i18n("Cancel")
                    onClicked: view.confirmPid = -1
                }
            }
        }
    }
}
