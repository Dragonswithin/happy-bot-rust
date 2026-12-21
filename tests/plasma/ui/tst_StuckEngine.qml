// SPDX-License-Identifier: MIT
/*
 * The chat's card when Happy Bot's own local model got stuck (the maintainer's choice, 2026-12-06: explain
 * it and offer a restart, never restart by itself). The daemon's `error` event with code
 * `local_engine_stuck` becomes a "restart" entry (AssistantSession.qml `applyEvent`), drawn by
 * TranscriptEntry.qml with the daemon's sentence, the engine's own words and "Restart local model". The
 * button asks the daemon to restart the engine (`POST /models/local-engine/restart`,
 * `restartLocalEngine`); the card says it is restarting, then that it restarted (the button goes) or why
 * it failed (the button stays, to try again). The card follows a mascot theme and Native, also when the
 * theme changes while it is open. ResultsView.qml with a recording `request` stands in for the daemon;
 * nothing is sent anywhere.
 */
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 600
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }
    function i18np(one, many, count) { return count === 1 ? one : many; }
    function i18nc(context, text) { return text; }

    HappyBot.ResultsView {
        id: view
        anchors.fill: parent
        session: HappyBot.AssistantSession {
            id: session
            property var requests: []
            function request(method, path, body, success, failure) {
                requests.push({method, path, body, success, failure});
            }
        }
    }

    TestCase {
        name: "StuckEngine"
        when: windowShown

        readonly property string sentence: "Happy Bot's local model got stuck and stopped in the middle of the reply. "
            + "Restart it, then send your request again."
        readonly property string engineWords: "The model service reported an error: prediction aborted, token repeat limit reached"

        function init() {
            session.entries.clear();
            session.requests = [];
            session.chatParked = false;
        }

        function stuck() {
            session.applyEvent({type: "error", code: "local_engine_stuck", model: "local", message: sentence,
                                detail: engineWords});
            tryVerify(() => findChild(view, "restartLocalModel")?.visible === true);
            return findChild(view, "restartLocalModel");
        }

        function restarts() {
            return session.requests.filter(request => request.path === "/models/local-engine/restart");
        }

        function plate(item) {
            for (const child of item.children) {
                if (child.nativeLook !== undefined) return child;
            }
            return null;
        }

        function shownTexts() {
            const texts = [];
            const walk = item => {
                if (item.visible === false) return;
                if (typeof item.text === "string" && item.text.length && item.objectName !== "restartLocalModel")
                    texts.push(item.text);
                for (const child of item.children) walk(child);
            };
            walk(view);
            return texts;
        }

        function test_the_card_explains_and_the_restart_succeeds() {
            const button = stuck();
            compare(session.entries.get(0).kind, "restart");
            verify(shownTexts().includes(sentence));
            verify(shownTexts().includes(engineWords));
            verify(button.enabled);
            mouseClick(button);
            compare(restarts().length, 1);
            compare(session.entries.get(0).stage, "restarting");
            verify(!button.enabled);
            compare(findChild(view, "restartOutcome").text, "Restarting the local model…");
            restarts()[0].success({ok: true});
            tryCompare(findChild(view, "restartOutcome"), "text", "Restarted. Send your request again.");
            verify(!button.visible);
        }

        function test_a_failed_restart_says_why_and_can_be_tried_again() {
            const button = stuck();
            mouseClick(button);
            restarts()[0].failure({ok: false, error: "The local chat engine did not answer after the restart."});
            tryCompare(findChild(view, "restartOutcome"), "text", "The local chat engine did not answer after the restart.");
            verify(button.visible && button.enabled);
            mouseClick(button);
            compare(restarts().length, 2);
            restarts()[1].success({ok: true});
            tryCompare(session.entries.get(0), "stage", "restarted");
        }

        function test_another_error_keeps_the_plain_card() {
            session.applyEvent({type: "error", model: "local", message: engineWords});
            compare(session.entries.get(0).kind, "error");
            verify(!findChild(view, "restartLocalModel")?.visible);
        }

        function test_the_card_follows_the_theme_while_open() {
            const oldUi = session.ui, oldMascot = view.useRobotMascot;
            try {
                session.ui = Object.assign({}, oldUi, {robot_style: "orbit"});
                view.useRobotMascot = true;
                const button = stuck();
                const look = plate(button);
                verify(look !== null);
                tryCompare(look, "nativeLook", false);
                compare(look.accent, view.accent);
                view.useRobotMascot = false;
                tryCompare(look, "nativeLook", true);
                mouseClick(button);
                compare(restarts().length, 1);
                view.useRobotMascot = true;
                tryCompare(look, "nativeLook", false);
                restarts()[0].success({ok: true});
                tryCompare(findChild(view, "restartOutcome"), "text", "Restarted. Send your request again.");
            } finally {
                session.ui = oldUi;
                view.useRobotMascot = oldMascot;
            }
        }
    }
}
