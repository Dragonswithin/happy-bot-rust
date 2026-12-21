// SPDX-License-Identifier: MIT
// SelectionFix.qml, "Fix selected text": reading the noted selection, the rewrite, pasting it back (with the
// failure path main.qml answers by showing Happy Bot again), and ignoring answers to a request made before
// `stop`. The daemon is a fake that keeps each request's callbacks for the test to answer; nothing is sent.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    function i18n(text) { return text; }

    QtObject {
        id: daemon
        property var calls: []
        function request(method, path, body, ok, fail) {
            calls.push({method, path, body, ok, fail});
        }
        function last() { return calls[calls.length - 1]; }
    }

    HappyBot.SelectionFix {
        id: fix
        client: daemon
    }

    SignalSpy { id: started; target: fix; signalName: "replaceStarted" }
    SignalSpy { id: failed; target: fix; signalName: "replaceFailed" }

    TestCase {
        name: "SelectionFix"

        function init() {
            fix.stop();
            daemon.calls = [];
            started.clear();
            failed.clear();
        }

        function test_reads_rewrites_and_replaces() {
            fix.start();
            compare(fix.fixing.loading, true);
            compare(daemon.last().path, "/selection");
            daemon.last().ok({text: "teh cat", window: "w1"});
            compare(fix.fixing.text, "teh cat");

            fix.rewrite("fix", "");
            verify(fix.busy);
            compare(daemon.last().path, "/selection/rewrite");
            compare(daemon.last().body.style, "fix");
            daemon.last().ok({text: "the cat", replaces: true, model: "Local"});
            verify(!fix.busy);
            compare(fix.result, "the cat");
            verify(fix.replaces);
            compare(fix.model, "Local");

            fix.replace();
            compare(started.count, 1);
            verify(fix.replacing);
            compare(daemon.last().body.window, "w1");
            compare(daemon.last().body.text, "the cat");
            daemon.last().ok({});
            verify(!fix.replacing);
            compare(fix.fixing, null);  // done
        }

        function test_a_failed_paste_keeps_the_text_and_says_why() {
            fix.start();
            daemon.last().ok({text: "a", window: "w"});
            fix.rewrite("", "shorter please");
            compare(daemon.last().body.instruction, "shorter please");
            daemon.last().ok({text: "b"});
            fix.replace();
            daemon.last().fail({error: "No window"});
            compare(failed.count, 1);
            compare(fix.problem, "No window");
            compare(fix.fixing.text, "a");
        }

        function test_answers_after_stop_are_ignored() {
            fix.start();
            const read = daemon.last();
            fix.stop();
            read.ok({text: "late"});
            compare(fix.fixing, null);
            fix.start();
            daemon.last().ok({text: "x"});
            fix.rewrite("fix", "");
            const rewrite = daemon.last();
            fix.stop();
            rewrite.ok({text: "late"});
            compare(fix.result, "");
            verify(!fix.busy);
        }
    }
}
