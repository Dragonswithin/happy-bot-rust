// SPDX-License-Identifier: MIT
// QuickSettings.qml and PowerButtons.qml: the computer's state shown from the daemon's reading (what it does not
// have left out), each switch and button sending one change, sliders sending once they stop, and the power
// buttons asking before log out, restart and shut down. The daemon is a fake `session`; mascot look and Native.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 640
    height: 900
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }

    QtObject {
        id: daemon
        property var sent: []
        readonly property var initial: ({volume: {percent: 41, muted: false}, brightness: {percent: 70},
                              wifi: {on: true, network: "Home"}, bluetooth: {on: true}, dnd: {on: false},
                              night_light: null, power_profile: {current: "performance", choices: ["performance", "balanced", "power-saver"]},
                              keyboard: {layouts: [{short: "us", name: "English (US)"}], current: 0}, battery: null})
        property var state: initial
        property bool refuse: false
        function request(method, path, body, ok, fail) {
            sent = sent.concat([{method, path, body}]);
            if (refuse && method === "POST") { fail({error: "The tools for this are switched off in Happy Bot's settings."}); return; }
            if (path === "/quick-settings" && method === "POST") {
                const next = Object.assign({}, state);
                if (body.setting === "dnd") next.dnd = {on: body.value};
                if (body.setting === "power_profile") next.power_profile = Object.assign({}, state.power_profile, {current: body.value});
                state = next;
            }
            ok(path === "/quick-settings/session" ? {ok: true, message: "done"} : Object.assign({ok: true}, state));
        }
    }

    HappyBot.QuickSettings {
        id: page
        width: parent.width
        session: daemon
        accent: "#72c8bf"
    }

    TestCase {
        name: "QuickSettings"
        when: windowShown

        function init() {
            daemon.sent = [];
            daemon.refuse = false;
            daemon.state = daemon.initial;
            page.problem = "";
            page.load();
        }
        function posts() { return daemon.sent.filter(req => req.method === "POST"); }

        function test_shows_the_state_and_leaves_out_what_is_missing_data() {
            return [{tag: "mascot", nativeLook: false}, {tag: "Native", nativeLook: true}];
        }
        function test_shows_the_state_and_leaves_out_what_is_missing(look) {
            page.nativeLook = look.nativeLook;
            compare(findChild(page, "quickVolume").value, 41);
            verify(findChild(page, "quick-wifi").checked);
            const wifi = findChild(page, "quick-wifi");
            tryVerify(() => wifi.mapToItem(page, 0, 0).x > page.width / 2);  // switches line up on the right
            const dnd = findChild(page, "quick-dnd");
            compare(dnd.mapToItem(page, 0, 0).x, wifi.mapToItem(page, 0, 0).x);  // in one column
            verify(!findChild(page, "quick-dnd").checked);
            verify(!findChild(page, "quick-night_light"));  // no night light here: left out
            verify(!findChild(page, "quickBattery").visible);  // no battery
            verify(findChild(page, "quickProfile-performance").checked);
        }

        function test_a_switch_and_a_profile_send_one_change_each() {
            const dnd = findChild(page, "quick-dnd");
            dnd.toggle();
            dnd.toggled();
            compare(posts()[0].body, {setting: "dnd", value: true});
            tryVerify(() => findChild(page, "quick-dnd").checked);
            findChild(page, "quickProfile-balanced").clicked();
            compare(posts()[1].body, {setting: "power_profile", value: "balanced"});
            tryVerify(() => findChild(page, "quickProfile-balanced").checked);
        }

        function test_a_slider_sends_once_it_stops() {
            const volume = findChild(page, "quickVolume");
            for (const value of [45, 50, 55]) {
                volume.value = value;
                volume.moved();
            }
            compare(posts().length, 0);  // not every step
            tryVerify(() => posts().length === 1);
            compare(posts()[0].body, {setting: "volume", value: 55});
            daemon.state = Object.assign({}, daemon.state, {volume: {percent: 30, muted: false}});
            page.load();  // changed elsewhere: the slider follows again after a drag
            tryCompare(volume, "value", 30);
        }

        function test_a_refusal_shows_at_the_top() {
            daemon.refuse = true;
            findChild(page, "quick-bluetooth").toggled();
            verify(findChild(page, "quickSettingsProblem").text.indexOf("switched off") >= 0);
        }

        function test_power_buttons_ask_before_closing_applications() {
            findChild(page, "power-lock").clicked();
            compare(posts()[0].body, {action: "lock", confirmed: false});
            findChild(page, "power-restart").clicked();
            compare(posts().length, 1);  // nothing sent yet: it asks first
            const confirm = findChild(page, "powerConfirm");
            verify(confirm.visible);
            findChild(page, "powerConfirmNo").clicked();
            verify(!confirm.visible);
            findChild(page, "power-shutdown").clicked();
            findChild(page, "powerConfirmYes").clicked();
            compare(posts()[1].body, {action: "shutdown", confirmed: true});
            verify(!confirm.visible);
        }
    }
}
