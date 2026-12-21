// SPDX-License-Identifier: MIT
// Hands-free in the Voice typing step (SetupVoice.qml with HandsFreeSetup.qml): with voice typing on, the
// "Hands-free" switch posts on:true, the panel follows the install's step until it listens, shows "Stop
// talking" during a conversation and sends it, and switching it off posts on:false. Its controls follow a
// switch between a mascot look and Native and still work afterwards. The daemon is a fake `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    id: root
    width: 700
    height: 1600
    property var controlAppearance: store.settings.ui
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: store
        property var settings: ({voice: {input_engine: "whisper_cli", whisper_model: "/m.bin", language: "en", enabled: true},
                                 agent: {}, ui: {robot_mascot: true, robot_style: "orbit"}})
        property var sent: []
        property var view: ({ok: true, on: false, installed: false, listening: false, talking: false,
                             job: {state: "idle", step: "", error: ""}, problem: ""})
        property var client: ({request: function(method, path, body, ok, fail) {
            store.sent = store.sent.concat([{method, path, body}]);
            if (path === "/voice/hands-free" && method === "GET") ok(store.view);
            else if (path === "/voice/hands-free") {
                store.view = body.on ? Object.assign({}, store.view, {job: {state: "working", step: "Downloading the wake word model (41 MB)", error: ""}})
                                     : Object.assign({}, store.view, {on: false, listening: false});
                ok(store.view);
            } else if (path === "/voice/hands-free/stop") {
                store.view = Object.assign({}, store.view, {talking: false});
                ok(store.view);
            } else fail({error: "not faked"});
        }})
        function save(change, done) {
            const copy = JSON.parse(JSON.stringify(store.settings));
            change(copy);
            store.settings = copy;
            if (done) done();
        }
        function reload() {}
    }

    HappyBot.SetupVoice { id: voice; width: parent.width; page: store; options: ({speech_model: "base", whisper_cli: true}) }

    // The look a control draws: its own (SetupCheckBox) or its themed decoration's.
    function nativeLook(control) {
        if (control.nativeLook !== undefined) return control.nativeLook;
        for (const child of control.children) {
            if (child.theme && child.theme.nativeLook !== undefined) return child.theme.nativeLook;
            if (child.nativeLook !== undefined) return child.nativeLook;
        }
        return undefined;
    }
    function setLook(ui) { store.settings = Object.assign({}, store.settings, {ui: ui}); }
    function last() { return store.sent[store.sent.length - 1]; }

    TestCase {
        name: "HandsFree"
        when: windowShown

        function test_switching_on_follows_the_install_and_a_conversation_stops() {
            const panel = findChild(voice, "handsFreeSetup");
            verify(panel.visible);
            panel.pollMs = 50;
            tryVerify(() => panel.info !== null);
            const toggle = findChild(voice, "handsFree");
            compare(nativeLook(toggle), false);
            waitForRendering(voice);
            mouseClick(toggle);
            compare([last().path, last().body.on], ["/voice/hands-free", true]);
            tryCompare(findChild(voice, "handsFreeStep"), "text", "Downloading the wake word model (41 MB)");
            setLook({robot_mascot: false});  // Native while the install runs
            tryVerify(() => nativeLook(findChild(voice, "handsFree")) === true);
            store.view = {ok: true, on: true, installed: true, listening: true, talking: true,
                          job: {state: "done", step: "", error: ""}, problem: ""};
            tryCompare(findChild(voice, "handsFreeState"), "text", "Talking with you now.");
            waitForRendering(voice);
            mouseClick(findChild(voice, "handsFreeStop"));
            compare(last().path, "/voice/hands-free/stop");
            tryCompare(findChild(voice, "handsFreeState"), "text", "Listening for “Hey Happy Bot”.");
            setLook({robot_mascot: true, robot_style: "sprig"});
            tryVerify(() => nativeLook(findChild(voice, "handsFree")) === false);
            waitForRendering(voice);
            mouseClick(findChild(voice, "handsFree"));
            compare([last().path, last().body.on], ["/voice/hands-free", false]);
        }
    }
}
