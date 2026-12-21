// SPDX-License-Identifier: MIT
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 850
    function i18n(text) { return text; }
    function i18np(one, many, n) { return (n === 1 ? one : many).replace("%1", n); }

    QtObject {
        id: api
        property var settings: ({ui: {robot_mascot: true, robot_style: "orbit"}, agent: {notify_after_seconds: 60}})
        function request(method, path, body, success, failure) {
            if (path === "/system/overview") {
                success({health:{sensors:[{id:"cpu", device:"Processor", label:"Package", raw:41, unit:"°C",
                    recommended:{low:null, high:80, critical:95}}], drives:[{id:"usb", label:"USB drive", known:false, can_grant:true}]}});
                return;
            }
            if (method === "POST" && path === "/ui") {
                settings.ui = Object.assign({}, settings.ui, body.changes);
                success({ui: settings.ui});
            } else {
                if (method === "PUT") settings = body.settings;
                success({settings: settings});
            }
        }
    }
    HappyBot.ConfigNotifications { id: page; anchors.fill: parent; client: api }
    TestCase {
        name: "NotificationPreferences"
        when: windowShown
        function test_sensor_link() {
            let opened = false;
            page.openSystemInfo = () => { opened = true; };
            const link = findChild(page, "openSystemInfo");
            tryVerify(() => link.visible);
            verify(!findChild(page, "configureSensors"));
            link.clicked();
            verify(opened);
        }
        function test_independent_choices_and_master() {
            const updates = findChild(page, "nudge_updates");
            const disk = findChild(page, "nudge_disk");
            const master = findChild(page, "mascot_nudges");
            tryVerify(() => updates.visible && updates.checked);
            compare(updates.accent, HappyBot.Look.robotDesign("orbit").accent);
            mouseClick(updates);
            compare(api.settings.ui.nudge_updates, false);
            verify(disk.checked);
            mouseClick(master);
            verify(!disk.enabled);
            api.settings.ui = Object.assign({}, api.settings.ui, {robot_mascot: false});
            page.setNudge("mascot_nudges", true);
            verify(disk.nativeLook && disk.enabled && disk.checked);
            verify(!updates.checked);
            mouseClick(disk);
            compare(api.settings.ui.nudge_disk, false);
            const smart = findChild(page, "notify_smart");
            verify(smart.nativeLook && smart.checked);
            mouseClick(smart);
            compare(api.settings.ui.notify_smart, false);
            verify(findChild(page, "notify_temperature").checked);
            const completed = findChild(page, "notifyWhenDone");
            mouseClick(completed);
            compare(api.settings.agent.notify_after_seconds, 0);
            verify(!findChild(page, "notifyAfterPresets").visible);
        }
    }
}
