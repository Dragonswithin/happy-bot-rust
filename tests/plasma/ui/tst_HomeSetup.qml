// SPDX-License-Identifier: MIT
// HomeSetup.qml, the wizard's Home Assistant step: "Connect my Home Assistant…" opens the form; Connect
// sends the address, the token and whether to add Home Assistant's own tools, then shows where it is
// connected; Change with the token left empty sends null so the saved one is kept; Disconnect forgets it.
// The form follows a switch between a mascot look and Native while open and still works afterwards.
// With none connected, "Set up Home Assistant" needs a password of 8 characters, sends it, follows the
// setup's step until it is done, then offers "Open Home Assistant" (not pressed: it opens the browser)
// and "Remove Home Assistant", which sends whether to delete its data. The daemon is a fake `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 760
    height: 1200
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: store
        property var sent: []
        readonly property var noOwn: ({set_up: false, in_use: false, user: "", url: "", job: {state: "idle", step: "", error: ""}})
        property var view: ({ok: true, url: "", has_token: false, ready: false, name: "", mcp: false, own: noOwn})
        property var client: ({request: function(method, path, body, ok, fail) {
            store.sent = store.sent.concat([{method, path, body}]);
            if (path === "/home" && method === "GET") ok(store.view);
            else if (path === "/home") {
                if (body.token === "wrong") { fail({error: "Home Assistant did not accept the access token."}); return; }
                store.view = {ok: true, url: body.url, has_token: true, ready: true, name: "Hively Home", mcp: body.mcp, own: store.noOwn};
                ok(store.view);
            } else if (path === "/home/remove" || path === "/home/own/remove") {
                store.view = {ok: true, url: "", has_token: false, ready: false, name: "", mcp: false, own: store.noOwn};
                ok(store.view);
            } else if (path === "/home/setup") {
                store.view = Object.assign({}, store.view, {own: Object.assign({}, store.noOwn,
                    {job: {state: "working", step: "Downloading Home Assistant (about 2 GB)", error: ""}})});
                ok(store.view);
            } else fail({error: "not faked"});
        }})
        function reload() {}
    }

    HappyBot.HomeSetup { id: step; width: parent.width; page: store; accent: "#3daee9" }
    SignalSpy { id: configured; target: step; signalName: "configured" }
    SignalSpy { id: turnedOff; target: step; signalName: "turnedOff" }

    function last() { return store.sent[store.sent.length - 1]; }

    TestCase {
        name: "HomeSetup"
        when: windowShown

        function test_own_home_assistant_is_set_up_and_removed() {
            store.view = {ok: true, url: "", has_token: false, ready: false, name: "", mcp: false, own: store.noOwn};
            step.load();
            step.pollMs = 50;
            waitForRendering(step);
            verify(findChild(step, "homeOwnOffer").visible);
            compare(findChild(step, "homeOwnSetUp").enabled, false);
            findChild(step, "homeOwnPassword").text = "my-home-pass";
            step.nativeLook = true;  // Native with the offer open
            compare(findChild(step, "homeOwnSetUp").nativeLook, true);
            waitForRendering(step);
            mouseClick(findChild(step, "homeOwnSetUp"));
            compare([last().path, last().body.password], ["/home/setup", "my-home-pass"]);
            tryCompare(findChild(step, "homeOwnStep"), "text", "Downloading Home Assistant (about 2 GB)");
            const before = configured.count;
            store.view = {ok: true, url: "http://127.0.0.1:8123", has_token: true, ready: true, name: "", mcp: false,
                          own: {set_up: true, in_use: true, user: "ken", url: "http://127.0.0.1:8123",
                                job: {state: "done", step: "", error: ""}}};
            tryCompare(configured, "count", before + 1);
            tryVerify(() => findChild(step, "homeOwn").visible);
            verify(findChild(step, "homeOwnOpen").visible);
            step.nativeLook = false;
            waitForRendering(step);
            mouseClick(findChild(step, "homeDeleteData"));
            mouseClick(findChild(step, "homeOwnRemove"));
            compare([last().path, last().body.delete_data], ["/home/own/remove", true]);
            tryVerify(() => findChild(step, "homeOwnOffer").visible);
        }

        function test_connect_change_and_disconnect_in_both_looks() {
            tryVerify(() => step.info !== null);
            waitForRendering(step);
            mouseClick(findChild(step, "homeChange"));
            verify(findChild(step, "homeForm").visible);
            findChild(step, "homeUrl").text = "http://homeassistant.local:8123";
            findChild(step, "homeToken").text = "wrong";
            waitForRendering(step);
            mouseClick(findChild(step, "homeConnect"));
            compare(findChild(step, "homeProblem").message, "Home Assistant did not accept the access token.");
            // Switch to Native with the form open; the controls follow and still work.
            step.nativeLook = true;
            compare(findChild(step, "homeConnect").nativeLook, true);
            findChild(step, "homeToken").text = "good-token";
            waitForRendering(step);
            mouseClick(findChild(step, "homeMcp"));
            mouseClick(findChild(step, "homeConnect"));
            compare([last().body.url, last().body.token, last().body.mcp], ["http://homeassistant.local:8123", "good-token", true]);
            compare(configured.count, 1);
            verify(findChild(step, "homeConnected").visible);
            compare(findChild(step, "homeConnected").text, "Connected to Hively Home at http://homeassistant.local:8123.");
            step.nativeLook = false;
            waitForRendering(step);
            mouseClick(findChild(step, "homeChange"));
            compare(findChild(step, "homeToken").placeholderText, "Saved");
            verify(findChild(step, "homeMcp").checked);
            waitForRendering(step);
            mouseClick(findChild(step, "homeConnect"));
            compare(last().body.token, null);
            waitForRendering(step);
            mouseClick(findChild(step, "homeDisconnect"));
            compare(last().path, "/home/remove");
            compare(turnedOff.count, 1);
        }
    }
}
