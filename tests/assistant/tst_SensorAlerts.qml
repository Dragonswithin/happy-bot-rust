// SPDX-License-Identifier: MIT
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    id: host
    // Qt Test grabs a crop of the backing buffer in physical pixels.
    width: Math.ceil(860 * Math.max(1, Screen.devicePixelRatio))
    height: Math.ceil(920 * Math.max(1, Screen.devicePixelRatio))

    Happy.AssistantPage {
        id: page
        width: 760
        session: Happy.AssistantSession {
            id: api
            autoConnect: false
            property bool delayed: false
            property var writes: []
            property bool reverse: false
            property bool secondDrive: false
            property var accessRequests: []
            property int current: 44
            property int extra: 0
            function sample() {
                const sensors = [
                    {id:"zone", device:"acpitz", label:"thermal_zone1", display_name:"Firmware thermal zone · thermal_zone1",
                     value:current, raw:current, unit:"°C", high:160, critical:170, recommended:{high:160, critical:170}},
                    {id:"board", device:"acpitz", label:"temp1", value:42, raw:42, unit:"°C", advisory_high:100, recommended:{}},
                    {id:"fan", device:"cros_ec", label:"fan1", value:1800, raw:1800, unit:"RPM", low:100, high:2800, recommended:{low:100, high:2800}},
                    {id:"volts", device:"cros_ec", label:"in0", value:1.03, raw:1.03, unit:"V", recommended:{}}
                ];
                for (let i = 0; i < extra; ++i)
                    sensors.push({id:"extra" + i, device:"Board", label:"Probe " + i, unit:"°C", raw:20, value:20});
                if (reverse) sensors.reverse();
                const drives = [{id:"usb", temperature_id:"board", label:"USB drive", known:false, can_grant:true, temp:42}];
                if (secondDrive) drives.push({id:"ssd", label:"Internal drive", can_grant:true});
                return {cpu:{model:"CPU", cores:4, load:[]}, memory:{used:1000, total:10000},
                    network:{}, gpus:[], disks:[], history:{cpu:[], memory:[], disk:[], receive:[]},
                    health:{sampled:true, sensors, drives}};
            }
            function request(method, path, body, ok, failed) {
                if (path === "/system/overview") ok(sample());
                else if (path === "/health") ok({ui, setup:{model:true}});
                else if (path === "/system/smart-access") {
                    accessRequests = accessRequests.concat([body]);
                    ok({changed:body.drives});
                }
                else if (path === "/ui") {
                    const key = Object.keys(body.changes.sensor_rules)[0];
                    const rule = body.changes.sensor_rules[key];
                    const data = {key, rule, prior:body.expected_sensor_rules[key], ok, failed};
                    writes = writes.concat([data]);
                    if (!delayed) accept(data);
                }
            }
            function accept(edit) {
                const rules = Object.assign({}, ui.sensor_rules);
                if (edit.rule === null) delete rules[edit.key];
                else rules[edit.key] = edit.rule;
                edit.ok({ui:Object.assign({}, ui, {sensor_rules:rules})});
            }
        }
    }

    TestCase {
        name: "SensorAlerts"
        when: windowShown
        function item(name) {
            const control = findChild(page, name);
            verify(!!control, name);
            return control;
        }
        function open(section, id) {
            api.showSystemInfo();
            const card = item("systemCard-" + section);
            tryVerify(() => card.visible && card.width > 0);
            card.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Return);
            tryVerify(() => card.expanded && !!findChild(page, "sensorRow-" + id));
            const header = item("sensorRow-" + id);
            tryVerify(() => header.width > 0 && header.height > 0);
            verify(!findChild(page, "sensorSlider-high"));
            clickVisible(header);
            const editor = "sensorEnabled-" + (id.startsWith("smart:") ? "smart" : "high");
            // One CI run lost this click for no known reason. If it happens again, say what the click met.
            tryVerify(() => !!findChild(page, editor), 5000, findChild(page, editor) ? "" : describe(header));
            waitForRendering(page);
            const first = item("sensorEnabled-" + (id.startsWith("smart:") ? "smart" : "low"));
            tryVerify(() => inView(first));
        }
        function init() {
            api.ui = {robot_style:"rivet", robot_mascot:true, sensor_rules:{}, start_screen:["system"]};
            api.uiLoaded = true;
            api.delayed = false;
            api.reverse = false;
            api.secondDrive = false;
            api.accessRequests = [];
            api.extra = 0;
            api.current = 44;
            api.writes = [];
            page.width = 760;
        }
        function cleanup() {
            api.stopFinding();
            wait(20);
        }
        function enter(field, value) {
            field.forceActiveFocus(Qt.TabFocusReason);
            field.text = value;
            field.textEdited();
            keyClick(Qt.Key_Return);
        }
        function inView(control) {
            const flick = item("systemScroll");
            const y = control.mapToItem(flick, 0, 0).y;
            return control.height > 0 && y >= 0 && y + control.height <= flick.height + 1;
        }
        // Where `control` is, how the page scrolls and every item on its middle, the topmost last.
        function describe(control) {
            const flick = item("systemScroll");
            const root = page.Window.contentItem;
            const at = control.mapToItem(root, control.width / 2, control.height / 2);
            const items = [];
            const walk = parent => {
                for (const child of parent.children) {
                    if (!child.visible) continue;
                    if (child.contains(root.mapToItem(child, at.x, at.y)))
                        items.push(child.objectName || String(child).split(/[_(]/)[0]);
                    walk(child);
                }
            };
            walk(root);
            return JSON.stringify({x: at.x, y: at.y, width: control.width, height: control.height,
                                   focus: control.activeFocus, contentY: flick.contentY,
                                   velocity: flick.verticalVelocity, items});
        }
        function clickVisible(control) {
            if (!inView(control)) {
                control.forceActiveFocus(Qt.TabFocusReason);
                tryVerify(() => inView(control), 1600, control.objectName);
            }
            mouseClick(control);
        }
        function test_sensorOptions() {
            open("temperatures", "zone");
            enter(item("sensorValue-high"), "83");
            compare(api.ui.sensor_rules.zone.high, 83);
            clickVisible(item("sensorOptions"));
            const note = item("sensorNote");
            tryVerify(() => note.visible);
            enter(note, "Rear intake");
            enter(item("sensorOffset"), "-2.5");
            compare(api.ui.sensor_rules.zone.note, "Rear intake");
            compare(api.ui.sensor_rules.zone.offset, -2.5);
            compare(api.ui.sensor_rules.zone.high, 83);
            clickVisible(item("sensorIgnore"));
            compare(api.ui.sensor_rules.zone.mode, "ignore");
            compare(api.ui.sensor_rules.zone.note, "Rear intake");
            clickVisible(item("sensorIgnore"));
            compare(api.ui.sensor_rules.zone.high, 83);
            enter(item("sensorOffset"), "0");
            clickVisible(item("sensorReset-high"));
            compare(api.ui.sensor_rules.zone.mode, "recommended");
            compare(api.ui.sensor_rules.zone.note, "Rear intake");
            enter(note, "");
            compare(api.ui.sensor_rules.zone, undefined);
        }
        function test_otherSensors() {
            open("sensors", "fan");
            for (const key of ["low", "high", "critical"]) {
                verify(!item("sensorEnabled-" + key).checked);
                verify(!item("sensorSlider-" + key).enabled);
            }
            clickVisible(item("sensorEnabled-low"));
            compare(api.ui.sensor_rules.fan.low, 100);
            compare(api.ui.sensor_rules.fan.high, undefined);
            enter(item("sensorValue-low"), "380");
            clickVisible(item("sensorEnabled-low"));
            compare(api.ui.sensor_rules.fan, undefined);
            clickVisible(item("sensorEnabled-low"));
            compare(api.ui.sensor_rules.fan.low, 380);
            clickVisible(item("sensorRow-volts"));
            waitForRendering(page);
            tryVerify(() => inView(item("sensorEnabled-high")));
            clickVisible(item("sensorEnabled-high"));
            enter(item("sensorValue-high"), "1.25");
            compare(api.ui.sensor_rules.volts.high, 1.25);
            compare(api.ui.sensor_rules.fan.low, 380);
            clickVisible(item("sensorReset-high"));
            compare(api.ui.sensor_rules.volts, undefined);
            compare(api.ui.sensor_rules.fan.low, 380);
        }
        function test_driveAlerts() {
            open("drives", "smart:usb");
            const smart = item("sensorSlider-smart");
            verify(smart.enabled);
            verify(smart.Accessible.name.endsWith(" error"));
            verify(item("smartAccessButton").visible);
            smart.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Right);
            compare(api.ui.sensor_rules["smart:usb"].error_step, 2);
            verify(smart.Accessible.name.endsWith(" errors"));
            clickVisible(item("sensorEnabled-smart"));
            verify(!api.ui.sensor_rules["smart:usb"].enabled);
            clickVisible(item("sensorReset-smart"));
            compare(api.ui.sensor_rules["smart:usb"], undefined);
            clickVisible(item("sensorRow-board"));
            waitForRendering(page);
            tryVerify(() => !!findChild(page, "sensorSlider-high"));
            verify(!item("sensorSlider-high").enabled);
            tryVerify(() => item("sensorEnabled-critical").visible);
            clickVisible(item("sensorEnabled-critical"));
            verify(api.ui.sensor_rules.board.critical > 42);
            clickVisible(item("sensorReset-critical"));
            compare(api.ui.sensor_rules.board, undefined);
        }
        function test_individualDriveAccess() {
            api.secondDrive = true;
            open("drives", "smart:ssd");
            const access = item("driveAccess-ssd");
            const grant = findChild(access, "smartAccessButton");
            tryVerify(() => grant.visible && grant.enabled && grant.width > 0 && inView(grant));
            compare(api.accessRequests.length, 0);
            clickVisible(grant);
            compare(api.accessRequests.length, 1);
            compare(api.accessRequests[0].drives, ["ssd"]);
            verify(api.accessRequests[0].enable);
            verify(!findChild(page, "driveAccess-usb"));
        }
        function test_restoreCustomToRecommended() {
            api.ui = Object.assign({}, api.ui, {sensor_rules:{board:{mode:"custom", note:"Upper sensor"}}});
            open("temperatures", "board");
            verify(!item("sensorReset-high").enabled);
            tryVerify(() => item("sensorOptions").visible);
            clickVisible(item("sensorOptions"));
            tryVerify(() => item("sensorDefaults").enabled && inView(item("sensorDefaults")));
            clickVisible(item("sensorDefaults"));
            compare(api.ui.sensor_rules.board, {mode:"recommended", note:"Upper sensor"});
            verify(!item("sensorDefaults").enabled);
            enter(item("sensorOffset"), "1.25");
            clickVisible(item("sensorEnabled-high"));
            clickVisible(item("sensorReset-high"));
            compare(api.ui.sensor_rules.board.offset, 1.25);
            clickVisible(item("sensorDefaults"));
            compare(api.ui.sensor_rules.board, {mode:"recommended", note:"Upper sensor"});
        }
        function test_failedReenable() {
            open("sensors", "fan");
            clickVisible(item("sensorEnabled-low"));
            enter(item("sensorValue-low"), "500");
            clickVisible(item("sensorEnabled-low"));
            api.delayed = true;
            clickVisible(item("sensorEnabled-low"));
            api.writes[api.writes.length - 1].failed({error:"Busy"});
            verify(!item("sensorEnabled-low").checked);
            api.delayed = false;
            clickVisible(item("sensorEnabled-low"));
            compare(api.ui.sensor_rules.fan.low, 500);
            verify(!item("sensorError-fan").visible);
            item("sensorSlider-low").forceActiveFocus();
            keyClick(Qt.Key_Escape);
            tryVerify(() => !findChild(page, "sensorSlider-low"));
            verify(item("sensorRow-fan").activeFocus);
        }
        function test_delayedThenFailed() {
            open("temperatures", "zone");
            api.delayed = true;
            const enabled = item("sensorEnabled-high");
            clickVisible(enabled);
            clickVisible(item("sensorEnabled-low"));
            compare(api.writes.length, 1);
            verify(page.hasPageDraft);
            verify(!enabled.checked);
            api.accept(api.writes[0]);
            compare(api.writes.length, 2);
            compare(api.writes[1].prior.critical, 170);
            verify(api.writes[1].rule.low != null);
            clickVisible(item("sensorRow-board"));
            waitForRendering(page);
            tryVerify(() => inView(item("sensorEnabled-high")));
            clickVisible(item("sensorEnabled-high"));
            api.writes[1].failed({error:"Try again."});
            compare(api.writes.length, 3);
            compare(api.writes[2].key, "board");
            api.accept(api.writes[2]);
            verify(!page.hasPageDraft);
            compare(api.ui.sensor_rules.zone.low, undefined);
            compare(api.ui.sensor_rules.zone.critical, 170);
            compare(item("sensorError-zone").text, "Try again.");
            verify(api.ui.sensor_rules.board.high > 42);
        }
        function test_dragAndRefresh() {
            open("temperatures", "zone");
            const slider = item("sensorSlider-high");
            slider.forceActiveFocus(Qt.TabFocusReason);
            tryVerify(() => inView(slider));
            const y = slider.height / 2;
            mousePress(slider, slider.width * 0.9, y);
            mouseMove(slider, slider.width * 0.6, y);
            verify(slider.pressed);
            api.current = 64;
            api.reverse = true;
            tryVerify(() => item("temperatureCurrent").text.includes("64"));
            verify(slider.pressed);
            compare(item("sensorValue-high").text, String(slider.value));
            verify(item("temperatureSetPoints").text.includes(String(slider.value) + " °C"));
            mouseMove(slider, slider.width * 0.45, y);
            compare(api.writes.length, 0);
            mouseRelease(slider, slider.width * 0.45, y);
            compare(api.writes.length, 1);
            compare(api.writes[0].key, "zone");
            compare(api.ui.sensor_rules.zone.high, slider.value);
            verify(slider.value < 90 && slider.value > 65);
            tryVerify(() => item("sensorRow-board").mapToItem(page, 0, 0).y
                      < item("sensorRow-zone").mapToItem(page, 0, 0).y);
            waitForRendering(page);
            compare(item("sensorSlider-high").value, api.ui.sensor_rules.zone.high);
            clickVisible(item("sensorReset-high"));
            compare(api.writes[1].key, "zone");
            compare(api.ui.sensor_rules.zone, undefined);
        }
        function test_typingAcrossRefresh() {
            open("temperatures", "zone");
            const value = item("sensorValue-high");
            value.forceActiveFocus();
            value.selectAll();
            keyClick(Qt.Key_8);
            keyClick(Qt.Key_3);
            compare(value.text, "83");
            api.reverse = true;
            api.current = 56;
            tryVerify(() => item("temperatureCurrent").text.includes("56"));
            compare(api.writes.length, 0);
            verify(value.activeFocus);
            compare(value.text, "83");
            clickVisible(item("sensorRow-board"));
            compare(api.ui.sensor_rules.zone.high, 83);
            compare(api.ui.sensor_rules.board, undefined);
            tryVerify(() => item("sensorRow-board").mapToItem(page, 0, 0).y
                      < item("sensorRow-zone").mapToItem(page, 0, 0).y);
        }
        function test_saveOnBack() {
            open("temperatures", "zone");
            const value = item("sensorValue-high");
            value.forceActiveFocus();
            value.selectAll();
            keyClick(Qt.Key_8);
            keyClick(Qt.Key_1);
            mouseClick(item("assistantBack"));
            tryVerify(() => !findChild(page, "sensorValue-high"));
            compare(api.ui.sensor_rules.zone.high, 81);
        }
        function test_resetKeepsOtherLimits() {
            open("temperatures", "zone");
            clickVisible(item("sensorEnabled-low"));
            enter(item("sensorValue-low"), "-16.5");
            compare(item("sensorSlider-low").value, -16.5);
            enter(item("sensorValue-high"), "74");
            enter(item("sensorValue-critical"), "88");
            // Restoring 160 before 170 would put the warning above the alarm.
            clickVisible(item("sensorReset-high"));
            compare(api.ui.sensor_rules.zone.high, 74);
            compare(api.ui.sensor_rules.zone.critical, 88);
            verify(item("sensorError-zone").visible);
            clickVisible(item("sensorReset-critical"));
            clickVisible(item("sensorReset-high"));
            compare(api.ui.sensor_rules.zone.low, -16.5);
            compare(api.ui.sensor_rules.zone.critical, 170);
            compare(api.ui.sensor_rules.zone.high, 160);
            clickVisible(item("sensorReset-low"));
            compare(api.ui.sensor_rules.zone, undefined);
        }
        function test_narrow() {
            page.width = 380;
            open("temperatures", "zone");
            const value = item("sensorValue-high");
            verify(value.width > 45 && item("sensorSlider-high").width > 200);
            for (const name of ["sensorEnabled-critical", "sensorValue-critical", "sensorReset-critical", "sensorIgnore"]) {
                const control = item(name);
                const x = control.mapToItem(page, 0, 0).x;
                verify(x >= 0 && x + control.width <= page.width, name);
            }
            enter(value, "190");
            compare(api.writes.length, 0);
            verify(item("sensorError-zone").visible);
            compare(value.text, "160");
            enter(value, "85");
            compare(api.ui.sensor_rules.zone.high, 85);
            verify(!item("sensorError-zone").visible);
        }
        function test_bottomSensor() {
            api.extra = 14;
            api.showSystemInfo();
            const card = item("systemCard-temperatures");
            tryVerify(() => card.visible && card.width > 0);
            card.forceActiveFocus();
            keyClick(Qt.Key_Return);
            const flick = item("systemScroll");
            tryVerify(() => flick.contentHeight > flick.height && !!findChild(page, "sensorRow-extra13"));
            const header = item("sensorRow-extra13");
            header.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Return);
            tryVerify(() => !!findChild(page, "sensorOptions"));
            const options = item("sensorOptions");
            tryVerify(() => inView(header));
            if (options.mapToItem(header, 0, options.height).y <= flick.height - 24)
                tryVerify(() => inView(options));
            clickVisible(options);
            tryVerify(() => item("sensorNote").visible && inView(item("sensorNote")));
        }
        function test_visibleDigits_data() {
            return [{tag:"Native", mascot:false}, {tag:"Rivet", mascot:true}];
        }
        function test_visibleDigits(data) {
            api.ui = Object.assign({}, api.ui, {robot_mascot:data.mascot});
            open("temperatures", "zone");
            const field = item("sensorValue-high");
            compare(field.text, "160");
            tryVerify(() => inView(field));
            // Text can be populated but covered by the Plasma background.
            // Sample the center of the field, away from the focus outline.
            tryVerify(() => {
                const image = grabImage(host);
                const origin = field.mapToItem(host, 0, 0);
                const scale = page.Screen.devicePixelRatio;
                const pixel = (x, y) => image.pixel(Math.round((origin.x + x) * scale), Math.round((origin.y + y) * scale));
                const background = pixel(field.width * 0.16, field.height / 2);
                if (Happy.Look.contrast(field.color, background) < 4.5) return false;
                let ink = 0;
                for (let y = field.height * 0.25; y < field.height * 0.75; y++) {
                    for (let x = field.width * 0.25; x < field.width * 0.75; x++) {
                        if (Happy.Look.contrast(pixel(x,y), background) > 2.5) ink++;
                    }
                }
                return ink > 8;
            }, 1200, "The threshold digits are visible against the field background");
        }
        function test_temperature() {
            open("temperatures", "zone");
            const high = item("sensorSlider-high");
            const low = item("sensorSlider-low");
            const critical = item("sensorSlider-critical");
            compare(high.value, 160);
            compare(critical.value, 170);
            verify(!low.enabled);
            compare(high.theme.accent, Happy.Look.robotDesign("rivet").accent);
            verify(!high.theme.nativeLook);
            high.forceActiveFocus(Qt.TabFocusReason);
            keyClick(Qt.Key_Left);
            compare(api.ui.sensor_rules.zone.high, 159);
            compare(api.ui.sensor_rules.zone.critical, 170);
            clickVisible(item("sensorEnabled-critical"));
            verify(!critical.enabled);
            compare(api.ui.sensor_rules.zone.critical, undefined);
            compare(api.ui.sensor_rules.zone.high, 159);
            api.ui = Object.assign({}, api.ui, {robot_mascot:false});
            verify(high.theme.nativeLook && item("sensorEnabled-high").nativeLook);
            clickVisible(item("sensorReset-critical"));
            compare(api.ui.sensor_rules.zone.critical, 170);
            clickVisible(item("sensorReset-high"));
            compare(api.ui.sensor_rules.zone, undefined);
            compare(high.value, 160);
            item("sensorRow-zone").forceActiveFocus();
            keyClick(Qt.Key_Space);
            tryVerify(() => !findChild(page, "sensorSlider-high"));
        }
    }
}
