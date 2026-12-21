// SPDX-License-Identifier: MIT
// The Routines page (SetupRoutines.qml): "Add the morning briefing" asks the daemon for the ready-made
// routine (`GET /routines/briefing`), saves it like any added routine and opens it for editing; the
// editor's new triggers (a Bluetooth device, a monitor, battery power, login) save into the routine.
// The controls follow a switch between a mascot look and Native with the editor open and still work
// afterwards. The settings store (`page`) is a fake whose save applies the change at once.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    id: root
    width: 700
    height: 2200
    property var controlAppearance: ({robot_mascot: true, robot_style: "orbit"})
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: store
        property var settings: ({routines: {}, ui: root.controlAppearance})
        property var sent: []
        property var client: ({request: function(method, path, body, ok, fail) {
            store.sent = store.sent.concat([path]);
            if (path.startsWith("/routines/briefing"))
                ok({name: "Morning briefing", routine: {request: "Give me my morning briefing", schedule: "*-*-* 07:30",
                    watch_folder: "", drive_label: "", on_network: "", battery_below: 0, on_device: "",
                    on_battery_power: false, on_display: "", at_login: false, enabled: true}});
            else if (path === "/reminders") ok({reminders: []});
            else fail({error: "not faked"});
        }})
        function save(change, done) {
            const copy = JSON.parse(JSON.stringify(store.settings));
            change(copy);
            store.settings = copy;
            if (done) done();
        }
        function report(text, error) {}
    }

    HappyBot.SetupRoutines { id: routines; width: parent.width; page: store }

    // The page takes its look from the settings' `ui`, as ConfigRoutines.qml passes it.
    function setLook(ui) {
        root.controlAppearance = ui;
        store.settings = Object.assign({}, store.settings, {ui: ui});
    }

    // Whether a control's themed decoration (Plate, ChoiceIndicator or Field) draws the Native look.
    function nativeLook(control) {
        for (const child of control.children) {
            if (child.theme && child.theme.nativeLook !== undefined) return child.theme.nativeLook;
            if (child.nativeLook !== undefined) return child.nativeLook;
        }
        return undefined;
    }

    TestCase {
        name: "RoutinesPage"
        when: windowShown

        function test_the_briefing_is_added_and_its_triggers_saved_in_both_looks() {
            waitForRendering(routines);
            findChild(routines, "briefingPlace").text = "Seattle, US";
            mouseClick(findChild(routines, "addBriefing"));
            verify(store.sent.indexOf("/routines/briefing?place=Seattle%2C%20US") >= 0);
            const briefing = store.settings.routines["Morning briefing"];
            compare([briefing.schedule, briefing.enabled], ["*-*-* 07:30", true]);
            compare(routines.editingRoutine, "Morning briefing");
            tryVerify(() => findChild(routines, "routineAtLogin") !== null && findChild(routines, "routineAtLogin").visible);

            const atLogin = findChild(routines, "routineAtLogin");
            compare(nativeLook(atLogin), false);
            waitForRendering(routines);
            mouseClick(atLogin);
            compare(store.settings.routines["Morning briefing"].at_login, true);

            setLook({robot_mascot: false});  // Native, with the editor open
            tryVerify(() => nativeLook(findChild(routines, "routineOnBattery")) === true);
            waitForRendering(routines);
            mouseClick(findChild(routines, "routineOnBattery"));
            compare(store.settings.routines["Morning briefing"].on_battery_power, true);

            const device = findChild(routines, "routineDevice");
            device.forceActiveFocus();
            device.text = "WH-1000XM5";
            device.editingFinished();
            compare(store.settings.routines["Morning briefing"].on_device, "WH-1000XM5");
            setLook({robot_mascot: true, robot_style: "sprig"});
            const display = findChild(routines, "routineDisplay");
            tryVerify(() => nativeLook(display) === false);
            display.text = "any";
            display.editingFinished();
            compare(store.settings.routines["Morning briefing"].on_display, "any");
        }
    }
}
