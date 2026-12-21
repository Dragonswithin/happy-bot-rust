// SPDX-License-Identifier: MIT
// LocalEngine.qml, the engine settings in a local model's settings on the wizard's Chat step: context sizes
// with the memory each needs and the one suggested (one too big cannot be used; the recommended one in one
// press), keeping the model loaded and the memory saver, each sent as it changes; a model that is not on
// Happy Bot's engine shows nothing; the settings stay shown while the engine restarts; and a refused change
// snaps back to what is really in use; the CPU threads are explained, and "Tune for this computer" shows
// its progress and then the result. The daemon is a fake `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 640
    height: 600
    function i18n(text, value) { return value === undefined ? text : String(text).replace("%1", value); }

    QtObject {
        id: daemon
        property var sent: []
        property int reloads: 0
        property bool refuse: false  // POST is refused
        property bool down: false  // GET fails, as while the engine restarts
        property var tuneState: ({state: "working", message: "Measuring with 8 CPU threads", completed: 1, total: 4})
        property var plan: ({current: 24576, keep_alive: "5m", memory_saver: false, max: 262144, memory_gib: 23, weights_gib: 16.5, recommended: 49152,
                             threads: 0, cpu_threads: 32, tuning_summary: "",
                             choices: [{tokens: 24576, memory_gib: 19.6, fits: true}, {tokens: 49152, memory_gib: 21.2, fits: true},
                                       {tokens: 262144, memory_gib: 35, fits: false}]})
        property var client: ({request: function(method, path, body, ok, fail) {
            if (path.indexOf("name=online") >= 0) { fail({error: "Only models on Happy Bot's own engine"}); return; }
            if (path.indexOf("/tune") >= 0) {
                if (method === "POST") daemon.sent = daemon.sent.concat([{tune: true}]);
                ok(method === "POST" ? {state: "working", message: "Measuring with 16 CPU threads", completed: 0, total: 4}
                                     : daemon.tuneState);
                return;
            }
            if (method === "GET") { if (daemon.down) fail({error: "The local chat engine did not answer"}); else ok(daemon.plan); return; }
            if (daemon.refuse) { fail({error: "The engine did not start again with that change, so the previous settings were put back."}); return; }
            daemon.sent = daemon.sent.concat([body]);
            if (body.context) daemon.plan = Object.assign({}, daemon.plan, {current: body.context});
            if (body.keep_alive) daemon.plan = Object.assign({}, daemon.plan, {keep_alive: body.keep_alive});
            if (body.memory_saver !== undefined) daemon.plan = Object.assign({}, daemon.plan, {memory_saver: body.memory_saver});
            ok({ok: true, message: "Changed."});
        }})
        function reload() { reloads += 1 }
    }

    Column {
        width: parent.width
        HappyBot.LocalEngine { id: local; width: parent.width; page: daemon; name: "local" }
        HappyBot.LocalEngine { id: online; width: parent.width; page: daemon; name: "online" }
    }

    TestCase {
        name: "LocalEngine"
        when: windowShown

        function test_sizes_with_memory_a_suggestion_and_using_one() {
            verify(local.visible);
            verify(!online.visible);  // not on Happy Bot's engine: nothing to choose
            const sizes = findChild(local, "localContextSize");
            compare(sizes.count, 3);
            compare(sizes.currentIndex, 0);  // the size in use
            verify(local.describe(local.choices[1]).indexOf("Recommended") >= 0);
            verify(local.describe(local.choices[2]).indexOf("too big") >= 0);
            const use = findChild(local, "useLocalContext");
            verify(!use.enabled);  // already in use
            sizes.currentIndex = 2;
            verify(!use.enabled);  // does not fit
            verify(findChild(local, "localContextInUse").text.indexOf("24") >= 0);
            // One press applies the recommended size.
            mouseClick(findChild(local, "recommendedLocalContext"));
            compare(daemon.sent, [{context: 49152}]);
            compare(daemon.reloads, 1);
            compare(local.info.current, 49152);
            verify(!findChild(local, "recommendedLocalContext").visible);  // now in use
            // Another size from the list needs "Use this size".
            sizes.currentIndex = 0;
            verify(use.enabled);
            mouseClick(use);
            compare(daemon.sent[1], {context: 24576});
            // Keeping the model loaded and the memory saver are sent as they change.
            const keep = findChild(local, "localKeepAlive");
            compare(keep.currentIndex, 0);
            keep.activated(1);
            compare(daemon.sent[2], {keep_alive: "1h"});
            compare(keep.currentIndex, 1);
            const saver = findChild(local, "localMemorySaver");
            verify(!saver.checked);
            mouseClick(saver);
            compare(daemon.sent[3], {memory_saver: true});
            verify(saver.checked);
        }

        function test_threads_are_explained_and_tuning_shows_its_progress_and_result() {
            const threads = findChild(local, "localThreads");
            verify(threads.text.indexOf("Not measured yet") >= 0);
            verify(threads.text.indexOf("32") >= 0);
            const button = findChild(local, "tuneLocalEngine");
            button.clicked();
            compare(daemon.sent[daemon.sent.length - 1], {tune: true});
            verify(findChild(local, "localTuning").visible);
            verify(!button.enabled);  // one measurement at a time
            daemon.plan = Object.assign({}, daemon.plan, {threads: 8,
                tuning_summary: "The engine uses 8 of this computer's 32 CPU threads: about as fast as 16, with 41% less CPU."});
            daemon.tuneState = {state: "done", message: "The engine uses 8 of this computer's 32 CPU threads."};
            tryVerify(() => !findChild(local, "localTuning").visible, 8000);
            verify(threads.text.indexOf("41% less CPU") >= 0);  // the settings were read again
            verify(button.enabled);
        }

        function test_the_settings_stay_while_the_engine_restarts_and_a_refusal_snaps_back() {
            local.load();
            tryVerify(() => local.visible);
            daemon.down = true;  // the next read fails, as just after a restart
            const saver = findChild(local, "localMemorySaver");
            const before = saver.checked;
            mouseClick(saver);
            verify(local.visible);  // still shown, with the last values
            verify(findChild(local, "localMemorySaver").visible);
            daemon.down = false;
            daemon.refuse = true;
            const was = daemon.plan.memory_saver;
            mouseClick(findChild(local, "localMemorySaver"));
            compare(findChild(local, "localMemorySaver").checked, was);  // snapped back to what is in use
            verify(findChild(local, "localEngineMessage").message.indexOf("put back") >= 0);
            daemon.refuse = false;
        }
    }
}
