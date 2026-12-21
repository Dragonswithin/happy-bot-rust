// SPDX-License-Identifier: MIT
import QtQuick
import QtTest
import org.kde.kirigami as Kirigami
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 900
    height: 700

    function i18n(text, arg) { return arg === undefined ? text : text.replace("%1", arg); }
    function i18np(one, many, count) { return count === 1 ? one : many; }
    function i18nc(context, text) { return text; }

    HappyBot.ResultsView {
        id: view
        session: HappyBot.AssistantSession {
            id: session
            property var savedTasks: [{id: "1", text: "Existing task", group: "Home", due: "", done: false,
                                      priority: "none", repeat: "none", parent: "", reminder: ""}]
            property var taskPayload: null
            property int programRequests: 0
            property var smartRequest: null
            property string lastProgramPath: ""
            function request(method, path, body, success, failure) {
                if (path === "/attachments/preview") {
                    success({items: body.paths.map(path => ({name:path.split("/").pop(), kind:"image", digest:"fixture"}))});
                    return;
                }
                if (path.startsWith("/context/usage")) {
                    const model = path.endsWith("model=Wide") ? "Wide" : "Local";
                    success({context_usage: {model: model, used: 700,
                        capacity: model === "Wide" ? 8192 : 4096, estimated: true}});
                } else if (path === "/conversation?id=context-test") {
                    success({id: "context-test", model: "Local", events: [],
                        context_usage: {model: "Local", used: 3300, capacity: 4096, estimated: false}});
                } else if (path === "/tasks") {
                    if (method === "POST") {
                        taskPayload = body;
                        savedTasks = savedTasks.map(task => task.id === body.id ? Object.assign({}, task, body) : task);
                    }
                    success({tasks: savedTasks});
                } else if (path === "/system/smart-access") {
                    smartRequest = body;
                    success({ok:true, access_granted:body.enable, changed:body.drives});
                } else if (path === "/system/overview") {
                    success({cpu: {model: "Test CPU", cores: 8, percent: 25, load: []},
                        memory: {used: 67967000000, total: 100937000000}, history: {times:[1700000000, 1700000001], hardware_times:[1700000000, 1700000001], cpu: [20, 25], memory: [50, 50], receive: [50, 80], send: [20, 40], gpu: {test: [3, 7]}, disk: [42, 61], disk_by_device:{"/dev/sda1":[40, 60], "/dev/md127":[2, 1]}},
                        gpus: [{id: "test", name: "Test GPU", busy_percent: 7, memory_used: 25, memory_total: 50, shared_used: 0, shared_total: 75}], network: {interface: "enp191s0f1np1wide"}, disks: [{mount:"/", device:"/dev/sda1", label:"system", model:"Test SSD", total:200, used:100},
                            {mount:"/mnt/archive", device:"/dev/md127", label:"archive", raid:"raid5", total:400, used:200}],
                        health: {sampled:true, sensors:[{device:"Mainboard", label:"Ambient", display_name:"Ambient · Near the front intake", value:42, unit:"°C", high:80, critical:95, advisory_high:70, mode:"recommended"},
                            {device:"cros_ec", label:"fan1", note:"Front intake", value:1800, unit:"RPM"},
                            {device:"ucsi_source_psy_USBC000:002", label:"in0", friendly:"USB-C supply voltage", value:0, high:0, unit:"V"},
                            {device:"amdgpu", label:"PPT", friendly:"Chip power", mode:"custom", high:45, value:50, unit:"W", alarm:"High reading"}],
                            drives:[{label:"Test SSD", known:true, issues:{"Media errors":2}, temp:40, updated:1700000000},
                                    {id:"usb", label:"USB disk", known:false, can_grant:true, issues:{}},
                                    {id:"usb2", label:"Second USB disk", known:false, can_grant:true, issues:{}}]},
                        hardware: {model: "Test workstation", board: "Test board", drives: [{device: "/dev/sda", model: "Test drive", total: 200, rotational: 0}]},
                        os: {name: "Test Linux", logo: "test-linux", version: "1", kernel: "6.0", architecture: "x86_64", desktop: "KDE", session: "wayland"},
                        uptime_seconds: 4500, last_restart: "reboot"});
                } else if (path.startsWith("/system/programs?")) {
                    programRequests++;
                    lastProgramPath = path;
                    success({programs: []});
                }
            }
        }
    }

    HappyBot.PanelResults {
        id: panelResults
        session: view.session
        useRobotMascot: view.useRobotMascot
    }

    SignalSpy { id: moves; target: view; signalName: "windowMoved" }
    SignalSpy { id: closes; target: view; signalName: "closeRequested" }

    TestCase {
        name: "ViewHeading"
        when: windowShown
        property var heading

        function test_attachment_requires_vision_and_recovers_with_draft() {
            session.stageFiles([decodeURIComponent(Qt.resolvedUrl("../docs/images/happy-bot.webp").toString().slice(7))]);
            compare(session.staged.length, 1);
            session.models = [{name:"Text", vision:false}, {name:"Vision", vision:true}];
            session.chatModel = "Text";
            verify(session.incompatibleImage);
            verify(!session.ask("Describe this"));
            session.chatModel = "Vision";
            verify(!session.incompatibleImage);
            session.stageFiles([decodeURIComponent(Qt.resolvedUrl("../docs/images/happy-bot.webp").toString().slice(7))]);
            compare(session.staged.length, 1);
            session.sentDraft = "Describe this";
            session.sentKey = "";
            session.sentFiles = session.staged.slice();
            session.conversationId = "accepted-before-error";
            session.restoreFailedRequest();
            compare(session.chatDrafts[session.conversationId], "Describe this");
            compare(session.staged[0].name, "happy-bot.webp");
            session.applyHistoryClears({conversation_clear_revision: session.conversationClearRevision + 1});
            compare(session.staged.length, 0);
        }

        function initTestCase() {
            heading = findChild(view, "viewHeading");
            verify(heading);
            session.ui = Object.assign({}, session.ui, { start_screen: ["files", "web", "help", "system"] });
        }

        function init() {
            view.windowPosition = null;
            view.fieldAtBottom = false;
            session.stopFinding();
            session.selectionFix.stop();
            session.busy = false;  // a test that failed mid-reply must not leave the next one busy
            session.skynetMode = false;
            session.resetTranscript();
            view.startOnNextOpen = false;
            view.historyOpen = false;
            tryCompare(view, "sidebarShownWidth", 0);
            view.clearInput();
            session.chatDrafts = {};
            session.history = [];
            session.models = [];
            session.chatModel = "";
        }

        function visibleMatches(item, predicate) {
            if (!item.visible) return [];
            let matches = predicate(item) ? [item] : [];
            for (const child of item.children)
                matches = matches.concat(visibleMatches(child, predicate));
            return matches;
        }

        function button(item, text) {
            if (!item.visible) return null;
            if (item.text === text && typeof item.clicked === "function") return item;
            for (const child of item.children) {
                const found = button(child, text);
                if (found) return found;
            }
            return null;
        }

        function test_title_is_whole_unless_the_row_is_short() {
            // The layout gives whole pixels; a title a fraction of a pixel short elided ("Ho…" for Home).
            tryCompare(heading, "text", "Home");
            waitForRendering(view);
            verify(!heading.truncated, "Home shows whole");
            try {
                session.appendEntry("user", "Check volume");
                session.busy = true;
                tryCompare(findChild(view, "chatActivityButton"), "visible", true);
                tryCompare(heading, "text", "Chat with Happy Bot");
                waitForRendering(view);
                verify(!heading.truncated, "the chat title shows whole beside the activity button when there is room");
            } finally {
                session.busy = false;
            }
        }

        function test_chat_activity_details() {
            session.ui = Object.assign({}, session.ui, {robot_style: "sprig"});
            view.useRobotMascot = true;
            session.appendEntry("user", "Check volume");
            session.busy = true;
            session.applyEvent({type:"start", conversation_id:"activity", model:"Local"});
            const activity = findChild(view, "chatActivityButton");
            const details = findChild(view, "chatActivityDetails");
            tryCompare(activity, "visible", true);
            compare(activity.text, "Waiting");
            mouseClick(activity);
            tryCompare(details, "visible", true);
            compare(details.nativeLook, false);
            verify(details.text.includes("Local"));
            session.applyEvent({type:"thinking"});
            compare(activity.text, "Deciding");
            session.applyEvent({type:"tool_call", name:"get_volume", id:"v"});
            compare(activity.text, "Checking volume");
            view.useRobotMascot = false;
            compare(details.nativeLook, true);
            session.applyEvent({type:"tool_result", id:"v", name:"get_volume", ok:true});
            compare(activity.text, "Processing");
            session.applyEvent({type:"text_delta", text:"42%"});
            compare(activity.text, "Answering");
            mouseClick(activity);
            tryCompare(details, "visible", false);
            session.busy = false;
        }

        function test_action_icon_follows_theme_into_the_page() {
            const originalUi = session.ui;
            const originalMascot = view.useRobotMascot;
            try {
                session.ui = Object.assign({}, session.ui, {robot_style: "orbit"});
                view.useRobotMascot = true;
                const card = findChild(view, "startTile-files");
                const icon = findChild(card, "startTileIcon");
                tryVerify(() => icon.valid && String(icon.source).endsWith("/images/actions/files.svg"));
                waitForRendering(icon);
                const pixels = grabImage(view);
                const origin = icon.mapToItem(view, 0, 0);
                let inkPixels = 0;
                for (let y = 0; y < icon.height; y++)
                    for (let x = 0; x < icon.width; x++) {
                        const sample = pixels.pixel(Math.round(origin.x + x), Math.round(origin.y + y));
                        if (Math.abs(sample.r - icon.ink.r) < 0.035 && Math.abs(sample.g - icon.ink.g) < 0.035
                                && Math.abs(sample.b - icon.ink.b) < 0.035) inkPixels++;
                    }
                verify(inkPixels > 4, "the icon renders in the active foreground colour");
                mouseClick(card);
                const titleIcon = findChild(view, "viewHeadingIcon");
                tryVerify(() => titleIcon.valid && String(titleIcon.source) === String(icon.source));
                verify(titleIcon.bundled);
                view.useRobotMascot = false;
                tryCompare(titleIcon, "source", "folder-open-symbolic");
                verify(!titleIcon.bundled);
                mouseClick(button(view, "Back"));
                tryCompare(heading, "text", "Home");
                mouseClick(card);
                tryCompare(heading, "text", "Find a file");
            } finally {
                session.stopFinding();
                session.ui = originalUi;
                view.useRobotMascot = originalMascot;
            }
        }

        function test_startScreenTiles_data() {
            const cases = [];
            for (const saved of [false, true])
                for (const text of ["Find a file", "Search the web", "System info", "Desktop help"])
                    cases.push({ tag: text + (saved ? " with sidebar" : ""), text, saved });
            return cases;
        }

        function test_startScreenTiles(data) {
            view.useRobotMascot = true;
            view.fieldAtBottom = data.saved;
            session.history = data.saved ? [{ id: "a", title: "Saved chat", updated: 0 }] : [];
            const width = view.width;
            compare(heading.text, "Home");
            const surface = view.gradient;
            verify(surface !== null);
            tryVerify(() => !!button(view, data.text));
            waitForRendering(view);
            mouseClick(button(view, data.text));
            tryCompare(heading, "text", data.text);
            verify(!button(view, "Show conversations"));  // a tool's view has no drawer handle
            verify(!view.sidebarVisible);
            compare(view.gradient, surface);
            compare(view.width, width);
            // System info fits what it shows; the finders and help keep the height setting.
            if (view.fitsContent)
                tryVerify(() => Math.abs(view.height - Math.min(view.fitLimit, Math.round(view.naturalHeight))) <= 1);
            else
                compare(view.height, view.heightInGridUnits * Kirigami.Units.gridUnit);
            compare(view.fitsContent, data.text === "System info");
            waitForRendering(view);
            const back = button(view, "Back");
            const position = back.mapToItem(view, 0, 0);
            verify(position.x < Kirigami.Units.gridUnit * 2);
            verify(position.y + back.height >= view.height - Kirigami.Units.gridUnit * 1.5);
            mouseClick(back);
            tryCompare(heading, "text", "Home");
        }

        function test_backgroundDragsButControlsStayClickable() {
            view.windowPosition = () => Qt.point(40, 80);
            moves.clear();
            closes.clear();
            verify(!button(view, "Settings"));
            mouseDrag(view, 8, view.height - 11, 45, -5);
            compare(moves.count, 1);
            compare(moves.signalArguments[0][0], Qt.point(85, 75));

            moves.clear();
            mouseDrag(view, Math.round(view.width / 2), 55, 45, 0);
            compare(moves.count, 0);
            mouseClick(button(view, "Close (Esc)"));
            compare(closes.count, 1);
        }

        function test_panelAndToolsShareEachMascotPalette() {
            view.useRobotMascot = true;
            session.voiceEnabled = true;
            const mic = findChild(view, "themedMicrophone");
            verify(mic && mic.visible);
            const colors = new Set();
            for (const design of HappyBot.Look.robotStyles) {
                session.ui = Object.assign({}, session.ui, {robot_style: design.id});
                compare(view.accent, Qt.color(design.accent));
                compare(mic.accent, view.accent);
                compare(panelResults.mainItem.accent, view.accent);
                compare(panelResults.mainItem.gradient.stops[1].color, view.gradient.stops[1].color);
                colors.add(String(view.accent));
            }
            compare(colors.size, 10);
            session.listening = true;
            verify(mic.recording);
            session.listening = false;
            session.voiceEnabled = false;
            view.useRobotMascot = false;
            compare(panelResults.mainItem.accent, view.accent);
            verify(view.nativeLook && panelResults.mainItem.nativeLook && mic.nativeLook);
            compare(view.gradient, null);
            session.ui = Object.assign({}, session.ui, {robot_style: "pip"});
        }

        function test_modelSelector() {
            session.models = [{name: "Local AI"}, {name: "Hosted AI", online: true}];
            const picker = findChild(view, "chatModelPicker");
            tryVerify(() => picker.visible);
            tryVerify(() => picker.width > 0);
            waitForRendering(view);
            mouseClick(picker);
            tryVerify(() => picker.popup.visible);
            keyClick(Qt.Key_Down);
            keyClick(Qt.Key_Return);
            tryCompare(session, "chatModel", "Local AI");
            compare(picker.displayText, "Local AI");
            // Setup has no use for it: hidden in the setup wizard, back afterwards.
            view.firstRunWizardOpen = true;
            verify(!picker.visible);
            view.firstRunWizardOpen = false;
            verify(picker.visible);
            const loaded = session.uiLoaded;
            session.uiLoaded = true;  // setup's start screen needs a running daemon
            view.revisitingSetup = true;
            verify(view.firstRunVisible);
            verify(!picker.visible);
            view.revisitingSetup = false;
            session.uiLoaded = loaded;
            verify(picker.visible);
        }

        function test_contextMeterTracksProviderFallbackAndModelSelection() {
            session.models = [{name: "Local", context_window: 4096}, {name: "Unknown", context_window: 0},
                              {name: "Wide", context_window: 8192}];
            const meter = findChild(view, "assistantContextMeter");
            session.applyEvent({type: "context_usage", model: "Local", used: 800, estimated: true});
            verify(meter.visible && meter.detail.includes("Estimated"));
            session.applyEvent({type: "context_usage", model: "Local", used: 3700, estimated: false});
            verify(meter.nearLimit);
            verify(meter.detail.includes("Provider reported"));
            wait(0);  // the input box, just moved into Home's card, takes its focus back first
            meter.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Space);
            verify(meter.checked);
            meter.checked = false;
            session.applyEvent({type: "context_usage", model: "Unknown", used: 8000, estimated: false});
            verify(!meter.nearLimit);
            verify(meter.detail.includes("capacity unavailable"));
            session.chatModel = "Wide";
            compare(meter.capacity, 8192);
            compare(meter.used, 700);
            session.openConversation("context-test");
            compare(meter.capacity, 4096);
            compare(meter.used, 3300);
            verify(meter.nearLimit);
            session.resetTranscript();
            compare(meter.used, 700);
            verify(!meter.nearLimit);
        }

        function test_tasksScreenEditsSharedTask() {
            session.showTasks();
            compare(heading.text, "Tasks");
            const tasks = findChild(view, "assistantTasks");
            tryCompare(tasks, "visible", true);
            tryCompare(tasks, "tasks", session.savedTasks);
            tasks.edit(tasks.tasks[0]);
            const title = findChild(tasks, "taskTitle");
            tryCompare(title, "activeFocus", true);
            keyClick(Qt.Key_A, Qt.ControlModifier);
            keyClick(Qt.Key_E);
            keyClick(Qt.Key_Return);
            tryCompare(tasks, "draft", null);
            compare(session.taskPayload.action, "edit");
            compare(session.taskPayload.text.toLowerCase(), "e");
            tryVerify(() => button(view, "Back").visible);
            mouseClick(button(view, "Back"));
            tryCompare(heading, "text", "Home");
        }

        function test_systemInfoOpensCardsThenDetails() {
            session.showSystemInfo();
            const processor = findChild(view, "systemCard-cpu");
            const memory = findChild(view, "systemCard-memory");
            const hardware = findChild(view, "systemCard-hardware");
            tryVerify(() => processor.visible && hardware.visible);
            compare(processor.expanded, false);
            for (const section of ["cpu", "memory", "network", "gpu-0", "drives"]) {
                const chart = findChild(view, "systemGraph-" + section);
                verify(chart && chart.visible);
            }
            verify(memory.visible);
            tryVerify(() => Math.abs(processor.width - processor.height) <= 1);
            // A long network name stops before the card's arrow; a long memory value shrinks to fit, whole.
            const networkTitle = findChild(view, "systemTitle-network");
            verify(networkTitle.truncated);
            verify(networkTitle.x + networkTitle.width <= networkTitle.parent.width - Kirigami.Units.iconSizes.small);
            const memoryValue = findChild(view, "systemValue-memory");
            verify(!memoryValue.truncated);
            verify(memoryValue.contentWidth <= memoryValue.width + 1);
            const activity = findChild(view, "systemCard-drives");
            verify(activity && activity.visible && activity !== hardware);
            verify(!findChild(view, "systemGraph-hardware").visible);
            compare(session.programRequests, 0);
            compare(findChild(view, "systemCard-uptime").uptimeFraction, 4500 / 86400);
            waitForRendering(view);
            verify(hardware.iconSummary);
            compare(findChild(view, "systemIcon-hardware").source, "cpu");
            hardware.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Return);
            tryCompare(hardware, "expanded", true);
            verify(!hardware.iconSummary);
            verify(hardware.detail.includes("Test board"));
            verify(findChild(view, "systemCard-storage") === null);
            compare(processor.visible, false);
            compare(session.programRequests, 0);
            mouseClick(button(view, "Back"));
            tryCompare(processor, "visible", true);
            const savedUi = session.ui, savedMascot = view.useRobotMascot;
            try {
                session.ui = Object.assign({}, session.ui, {robot_style: "orbit"});
                view.useRobotMascot = true;
                for (const [id, expected] of [["temperatures", "Ambient · Near the front intake"], ["sensors", "1800 RPM"]]) {
                    const card = findChild(view, "systemCard-" + id);
                    card.forceActiveFocus();
                    keyClick(Qt.Key_Return);
                    tryCompare(card, "expanded", true);
                    view.useRobotMascot = !view.useRobotMascot;
                    verify(visibleMatches(card, item => item.text === expected).length > 0);
                    if (id === "temperatures") {
                        verify(visibleMatches(card, item => item.text === "Now 42 °C").length === 1);
                        verify(visibleMatches(card, item => item.text === "Early warning after one minute above 70 °C").length === 1);
                        verify(visibleMatches(card, item => item.objectName === "temperatureSetPoints" &&
                            item.text.includes("High warning set point 80 °C") && item.text.includes("Critical set point 95 °C")).length === 1);
                    }
                    if (id === "sensors") {
                        const details = findChild(card, "otherSensorDetails");
                        for (const name of ["Embedded controller", "Front intake", "Fan 1", "USB-C port 2", "Chip power", "High reading"])
                            verify(visibleMatches(card, item => item.text === name).length === 1);
                        const ranges = () => visibleMatches(card, item => typeof item.text === "string" && item.text.includes("Device maximum 0 V"));
                        compare(ranges().length, 0);
                        details.forceActiveFocus();
                        keyClick(Qt.Key_Space);
                        tryVerify(() => ranges().length === 1);
                        view.useRobotMascot = !view.useRobotMascot;
                        details.forceActiveFocus();
                        keyClick(Qt.Key_Space);
                        tryVerify(() => ranges().length === 0);
                    }
                    mouseClick(button(view, "Back"));
                    tryCompare(processor, "visible", true);
                }
            } finally {
                session.ui = savedUi;
                view.useRobotMascot = savedMascot;
            }
            activity.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Return);
            tryCompare(activity, "expanded", true);
            const systemDisk = findChild(view, "diskActivityCard-/dev/sda1");
            const array = findChild(view, "diskActivityCard-/dev/md127");
            compare(systemDisk.title, "system");
            compare(array.title, "archive");
            verify(visibleMatches(array, item => item.text?.includes("RAID5") && item.text.includes("/mnt/archive")).length > 0);
            const deviceGraph = findChild(array, "diskActivityGraph-/dev/md127");
            compare(deviceGraph.values[1], 1);
            view.useRobotMascot = !savedMascot;
            deviceGraph.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Left);
            tryCompare(deviceGraph, "selected", 0);
            view.useRobotMascot = savedMascot;
            const healthSection = findChild(view, "driveHealthSection");
            verify(healthSection.visible && healthSection.mapToItem(view, 0, 0).y >= array.mapToItem(view, 0, array.height).y);
            verify(visibleMatches(healthSection, item => item.text === "Permission needed").length > 0);
            const grant = findChild(healthSection, "smartAccessButton");
            compare(visibleMatches(healthSection, item => item.objectName === "smartAccessButton").length, 1);
            grant.clicked();
            compare(session.smartRequest.drives.join(","), "usb,usb2");
            compare(session.smartRequest.enable, true);
            compare(grant.text, "Revoke access");
            grant.clicked();
            compare(session.smartRequest.enable, false);
            mouseClick(button(view, "Back"));
            tryCompare(processor, "visible", true);
            const network = findChild(view, "systemCard-network");
            network.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Return);
            tryCompare(network, "expanded", true);
            const download = findChild(view, "systemGraph-network");
            const plot = findChild(download, "historyGraphPlot");
            compare(download.values[1], 80);
            mouseMove(plot, 2, plot.height / 2);
            tryCompare(download, "selected", 0);
            verify(download.readout.includes("50 B/s"));
            mouseClick(plot, plot.width - 2, plot.height / 2);
            tryCompare(download, "selected", 1);
            keyClick(Qt.Key_Left);
            tryCompare(download, "selected", 0);
            verify(download.readout.includes(Qt.formatTime(new Date(1700000000000), "HH:mm:ss")));
            view.useRobotMascot = !view.useRobotMascot;
            mouseMove(plot, -5, -5);
            waitForRendering(view);
            download.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_End);
            tryCompare(download, "selected", 1);
            const touch = touchEvent(plot);
            touch.press(0, plot, 3, plot.height / 2).commit();
            touch.release(0, plot, 3, plot.height / 2).commit();
            tryCompare(download, "selected", 0);
            view.useRobotMascot = savedMascot;
            compare(findChild(view, "systemGraph-network-upload").values[1], 40);
            mouseClick(button(view, "Back"));
            tryCompare(processor, "visible", true);
            const uptime = findChild(view, "systemCard-uptime");
            uptime.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Return);
            tryCompare(uptime, "expanded", true);
            verify(uptime.detail.includes("Orderly reboot"));
            mouseClick(button(view, "Back"));
            tryCompare(processor, "visible", true);
            const os = findChild(view, "systemCard-os");
            verify(os && os.visible && os.iconSummary);
            compare(findChild(view, "systemIcon-os").source, "test-linux");
            os.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Return);
            tryCompare(os, "expanded", true);
            verify(!os.iconSummary);
            verify(os.detail.includes("6.0"));
            mouseClick(button(view, "Back"));
            tryCompare(processor, "visible", true);
            waitForRendering(view);
            mouseClick(processor);
            tryCompare(processor, "expanded", true);
            tryVerify(() => session.programRequests > 0);
            tryCompare(session, "lastProgramPath", "/system/programs?sort=cpu&order=desc");
            mouseClick(findChild(view, "systemSort-memory"));
            tryCompare(session, "lastProgramPath", "/system/programs?sort=memory&order=desc");
            mouseClick(findChild(view, "systemSort-memory"));
            tryCompare(session, "lastProgramPath", "/system/programs?sort=memory&order=asc");
            mouseClick(findChild(view, "systemSort-user"));
            tryCompare(session, "lastProgramPath", "/system/programs?sort=user&order=asc");
            mouseClick(button(view, "Back"));
            tryCompare(memory, "visible", true);
            waitForRendering(view);
            mouseClick(memory);
            tryCompare(memory, "expanded", true);
            verify(memory.detail.includes("System RAM available"));
            const vram = findChild(view, "memoryVram");
            const shared = findChild(view, "memorySharedGpu");
            verify(vram.visible && shared.visible);
            compare(vram.used, 25);
            compare(shared.used, 0);
            verify(shared.totalLabel.includes("driver limit"));
            tryCompare(session, "lastProgramPath", "/system/programs?sort=memory&order=desc");
            mouseClick(button(view, "Back"));
            tryCompare(hardware, "visible", true);
            mouseClick(button(view, "Back"));
            tryCompare(heading, "text", "Home");
        }

        function test_articleAndSelection() {
            view.historyOpen = true;
            session.startFinding("web");
            verify(!view.historyOpen && !view.chatNavigationVisible);
            session.reader.open("Robots", "Robots");
            verify(!view.chatNavigationVisible);
            compare(heading.text, "Offline library");  // the archive's own title once the daemon names it
            session.reader.close();
            compare(heading.text, "Search the web");
            session.stopFinding();
            session.selectionFix.fixing = { text: "hello", app: "Kate" };
            compare(heading.text, "Rewrite selected text");
            verify(!view.chatNavigationVisible);
        }

        function test_windowPinTogglesAndClearsOnDismiss() {
            const pin = findChild(view, "windowPin");
            compare(pin.text, "Pin window");
            mouseClick(pin);
            verify(view.windowPinned);
            compare(pin.text, "Unpin window");
            mouseClick(pin);
            verify(!view.windowPinned);
            mouseClick(pin);
            mouseClick(findChild(view, "assistantClose"));
            view.popupHidden();
            view.prepareOpen(Date.now());
            verify(!pin.checked);
            compare(heading.text, "Home");
        }

        function test_closeButtonThenImmediateReopenStartsFresh() {
            session.conversationId = "last";
            session.appendEntry("user", "Disk usage");
            view.setInput("What about Downloads?");
            waitForRendering(view);
            mouseClick(findChild(view, "assistantClose"));
            view.closingPopup();
            view.popupHidden();
            view.prepareOpen(view.hiddenAt + 1);
            compare(heading.text, "Home");
            verify(!view.sidebarVisible);
            compare(view.inputText, "");
            view.resumeChat("last");
            compare(view.inputText, "What about Downloads?");
            compare(session.entries.count, 1);
        }

        function test_a_picture_session_in_conversations_opens_make_a_picture() {
            view.parkChat();
            session.history = [{id: "pics", kind: "pictures", title: "a fox in snow", updated: 2},
                               {id: "a", title: "Storage", updated: 1}];
            waitForRendering(view);
            mouseClick(button(view, "Show conversations"));
            wait(250);
            const drawer = findChild(view, "conversationDrawer");
            tryCompare(drawer, "reveal", 1, 2000);
            // The drawer follows the outer frame and ends where the page begins.
            verify(view.border.width >= 1);
            compare(drawer.mapToItem(view, 0, 0).x, view.border.width + view.drawerGap);
            compare(drawer.mapToItem(view, drawer.width, 0).x, view.sidebarShownWidth);
            const row = findChild(view, "conversation-pics");
            verify(row.pictures);
            compare(row.Accessible.name, "Pictures: a fox in snow");
            mouseClick(row);
            compare(heading.text, "Make a picture");
            compare(session.pictureSession, "pics");
            // The drawer stays open on Make a picture, marks the open session, and still opens a chat.
            verify(view.sidebarVisible);
            verify(findChild(view, "drawerHandle").visible);
            verify(row.highlighted);
            mouseClick(findChild(view, "conversation-a"));
            verify(!view.picturesVisible);  // the chat (empty here) replaces the picture page
            verify(view.sidebarVisible);
            view.historyOpen = false;
            session.showPictures("");  // reached from the start screen: the handle is there, the drawer closed
            verify(findChild(view, "drawerHandle").visible && !view.sidebarVisible);
            session.stopFinding();
            session.history = [];
        }

        function test_reopenAndResumeDraft() {
            session.conversationId = "a";
            session.history = [{id: "a", title: "Storage", updated: 1}];
            session.appendEntry("user", "Check storage");
            view.setInput("And the second disk?");
            view.popupHidden();
            view.hiddenAt = 1000;
            view.prepareOpen(5000);
            compare(heading.text, "Storage");
            compare(view.inputText, "And the second disk?");
            view.hiddenAt = 5000;
            view.prepareOpen(36000);
            compare(heading.text, "Home");
            compare(view.inputText, "");
            waitForRendering(view);
            mouseClick(button(view, "Show conversations"));
            wait(250);
            mouseClick(findChild(view, "conversation-a"));
            compare(heading.text, "Storage");
            compare(view.inputText, "And the second disk?");
            compare(findChild(view, "drawerHandleIcon").source, HappyBot.Look.actionIcon("conversations-hide", view.nativeLook));
            // Back, as on every other screen, returns to the start screen from a chat and closes the drawer.
            const back = findChild(view, "assistantBack");
            verify(back.visible);
            mouseClick(back);
            compare(heading.text, "Home");
            verify(!back.visible);
            verify(!view.sidebarVisible);
            compare(session.entries.count, 1);
            session.busy = true;
            view.resumeChat("a");
            verify(session.busy);
            session.busy = false;
        }

        function test_drawerIconSwitchesWithOpenDrawer() {
            const mascot = view.useRobotMascot;
            const ui = session.ui;
            try {
                session.ui = Object.assign({}, ui, {robot_style: "orbit"});
                view.useRobotMascot = true;
                const handle = findChild(view, "drawerHandle");
                const icon = findChild(handle, "drawerHandleIcon");
                const content = findChild(view, "pageContent");
                session.history = [{id: "kept", title: "A saved chat", updated: 1}];
                verify(handle.width >= HappyBot.Look.touchTarget && handle.height >= HappyBot.Look.touchTarget);
                verify(handle.mapToItem(content, 0, handle.height).y <= 0);
                tryCompare(view, "sidebarShownWidth", 0);
                compare(content.mapToItem(view, 0, 0).x, 0);
                tryVerify(() => icon.valid && String(icon.source).endsWith("/conversations-show.svg"));
                const card = findChild(view, "startTile-files");
                const closedMargin = card.mapToItem(view, 0, 0).x;
                mouseClick(handle);
                tryVerify(() => icon.valid && String(icon.source).endsWith("/conversations-hide.svg"));
                const drawer = findChild(view, "conversationDrawer");
                if (Kirigami.Units.longDuration > 50)
                    tryVerify(() => drawer.reveal > 0 && drawer.reveal < 1);
                tryCompare(drawer, "reveal", 1);
                compare(content.mapToItem(view, 0, 0).x, view.sidebarShownWidth);
                compare(card.mapToItem(drawer, 0, 0).x - drawer.width, closedMargin);
                const row = findChild(drawer, "conversation-kept");
                mouseClick(findChild(row, "conversationDelete"));
                compare(drawer.confirming, "kept");
                view.useRobotMascot = false;
                tryVerify(() => icon.valid && icon.source === "sidebar-expand-left-symbolic");
                mouseClick(findChild(row, "conversationDeleteNo"));
                compare(drawer.confirming, "");
                mouseClick(handle);
                tryVerify(() => icon.valid && icon.source === "sidebar-collapse-left-symbolic");
                verify(!view.sidebarVisible);
                if (Kirigami.Units.longDuration > 50)
                    tryVerify(() => drawer.visible && drawer.reveal > 0 && drawer.reveal < 1);
                tryCompare(drawer, "visible", false);
            } finally {
                view.useRobotMascot = mascot;
                session.ui = ui;
            }
        }

        function test_drawerSelectSavedChatWithoutSending() {
            session.history = [{id: "pinned", title: "Older", updated: 1},
                               {id: "context-test", title: "Most recent", updated: 2}];
            compare(view.drawerChats.length, 2);
            verify(!view.sidebarVisible);
            tryCompare(findChild(view, "conversationDrawer"), "visible", false);
            const width = view.width;
            const handle = findChild(view, "drawerHandle");
            const icon = findChild(handle, "drawerHandleIcon");
            compare(icon.source, HappyBot.Look.actionIcon("conversations-show", view.nativeLook));
            mouseClick(button(view, "Show conversations"));
            verify(view.sidebarVisible);
            wait(250);
            compare(view.width, width + view.sidebarWidth);
            view.popupHidden();
            view.prepareOpen(Date.now());
            tryCompare(findChild(view, "conversationDrawer"), "visible", false);
            mouseClick(button(view, "Show conversations"));
            wait(250);
            mouseClick(findChild(view, "conversation-context-test"));
            compare(session.conversationId, "context-test");
            verify(view.sidebarVisible);
            // The handle only closes the drawer: the chat stays.
            mouseClick(button(view, "Hide conversations"));
            verify(!view.sidebarVisible);
            tryCompare(view, "width", width);
            compare(session.conversationId, "context-test");
            verify(!session.busy);
        }

        // A click with the mouse held still lands where the handle was (Wayland reuses the last pointer
        // position): the stand-in left there toggles the drawer back, until the pointer moves.
        function test_drawerTogglesTwiceWithoutMovingTheMouse() {
            session.history = [{id: "a", title: "Storage", updated: 1}];
            waitForRendering(view);
            const handle = findChild(view, "drawerHandle");
            const standIn = findChild(view, "drawerStandIn");
            const spot = handle.mapToItem(view, handle.width / 2, handle.height / 2);
            mouseMove(view, spot.x, spot.y);
            mouseClick(view, spot.x, spot.y);
            verify(view.sidebarVisible);
            tryVerify(() => handle.mapToItem(view, 0, 0).x > spot.x);  // the handle moved away from the pointer
            verify(standIn.visible);
            mouseClick(view, spot.x, spot.y);
            verify(!view.sidebarVisible);
            tryCompare(view, "sidebarShownWidth", 0);
            mouseMove(view, spot.x + 40, spot.y + 40);
            verify(!standIn.visible);  // a real pointer position turns it off
            mouseMove(view, spot.x, spot.y);
            mouseClick(view, spot.x, spot.y);  // the handle is back under the pointer
            verify(view.sidebarVisible);
            mouseMove(view, spot.x + 40, spot.y + 40);
            verify(!standIn.visible);
            view.historyOpen = false;
        }

        function test_firstMessageLeavesTheDrawerClosed() {
            const compactWidth = view.width;
            verify(!view.sidebarVisible);
            session.appendEntry("user", "Check storage");
            verify(!view.sidebarVisible);  // the drawer opens only from its handle
            tryCompare(view, "width", compactWidth);
            compare(view.drawerChats.length, 1);
            compare(view.drawerChats[0].title, "Check storage");
            session.applyEvent({type: "start", conversation_id: "first", title: "Storage check"});
            compare(view.drawerChats[0].id, "first");
            compare(heading.text, "Storage check");
            waitForRendering(view);
            mouseClick(button(view, "Show conversations"));
            verify(view.sidebarVisible);
            tryCompare(view, "width", compactWidth + view.sidebarWidth);
            keyClick(Qt.Key_Escape);  // Escape closes the drawer and keeps the chat
            verify(!view.sidebarVisible);
            compare(heading.text, "Storage check");
            mouseClick(button(view, "Show conversations"));
            mouseClick(findChild(view, "assistantBack"));
            compare(heading.text, "Home");
            verify(!view.sidebarVisible);
            tryCompare(view, "width", compactWidth);
        }

        function test_activityCoversTheTitleNotTheWindowButtons() {
            session.appendEntry("user", "Plan the trip");
            session.conversationId = "long";
            session.history = [{ id: "long", title: "A very long conversation title about planning the summer ferry trip to the islands and back again", updated: 0 }];
            const ids = ["newChat", "windowPin", "assistantClose"];
            tryCompare(findChild(view, "newChat"), "visible", true);
            waitForRendering(view);
            const place = name => findChild(view, name).mapToItem(view, 0, 0).x;
            const before = ids.map(place);
            const title = heading.width;
            session.busy = true;
            session.applyEvent({type:"start", conversation_id:"long", model:"Local"});
            const activity = findChild(view, "chatActivityButton");
            tryCompare(activity, "visible", true);
            waitForRendering(view);
            compare(ids.map(place), before, "the window buttons stay where they were");
            for (const name of ids) {
                const item = findChild(view, name);
                verify(item.mapToItem(view, 0, 0).x + item.width <= view.width, name + " stays inside the window");
            }
            verify(heading.width < title, "the title gives way to the activity button");
            compare(activity.width, activity.implicitWidth);
            session.busy = false;
            tryCompare(activity, "visible", false);
        }

        function test_skynetBannerWarnsWithoutMovingTheWindowButtons() {
            const banner = findChild(view, "skynetBanner");
            verify(!banner.visible);
            waitForRendering(view);
            const close = findChild(view, "assistantClose");
            const before = close.mapToItem(view, 0, 0);
            const headingHeight = view.naturalHeight;
            session.skynetMode = true;
            tryCompare(banner, "visible", true);
            waitForRendering(view);
            verify(banner.mapToItem(view, 0, 0).y >= before.y + close.height, "the warning sits under the title row");
            verify(banner.mapToItem(view, 0, 0).x + banner.width <= view.width, "and inside the window");
            compare(close.mapToItem(view, 0, 0).x, before.x);
            verify(view.naturalHeight > headingHeight, "the window makes room for it");
            view.useRobotMascot = false;  // Native, with the warning showing
            waitForRendering(view);
            verify(banner.visible);
            mouseClick(findChild(view, "windowPin"));
            verify(view.windowPinned, "the title row's buttons still work beside the warning");
            mouseClick(findChild(view, "windowPin"));
            view.useRobotMascot = true;
            session.skynetMode = false;
            tryCompare(banner, "visible", false);
        }

        function test_chatTitles() {
            session.appendEntry("user", "How do I tile windows?");
            compare(heading.text, "Chat with Happy Bot");
            session.conversationId = "a";
            session.history = [{ id: "a", title: "Tiling windows", updated: 0 }];
            compare(heading.text, "Tiling windows");
            session.helpWindow = { app: "Kate" };
            session.helpChat = true;
            compare(heading.text, "Help with Kate");
        }
    }
}
