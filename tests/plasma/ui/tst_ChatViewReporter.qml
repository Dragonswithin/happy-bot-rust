// SPDX-License-Identifier: MIT
// ChatViewReporter.qml: tells the daemon (a recording fake session) which chat a Happy Bot window shows, and ""
// when it closes or shows the start screen, a finder or another page, so the daemon can skip the "finished"
// notification for a chat being read (src/happy_bot/chat_view.py).
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    QtObject {
        id: fakeSession
        property var sent: []
        property string conversationId: ""
        property bool finding: false
        property bool chatParked: false
        property bool showingTasks: false
        property bool showingPictures: false
        property bool showingSystem: false
        property var entries: QtObject { property int count: 0 }
        function request(method, path, body, ok, fail) {
            sent = sent.concat([{method, path, body}]);
        }
    }

    HappyBot.ChatViewReporter {
        id: reporter
        session: fakeSession
        client: "app"
    }

    TestCase {
        name: "ChatViewReporter"

        function lastReported() {
            const last = fakeSession.sent[fakeSession.sent.length - 1];
            compare(last.path, "/chat/viewing");
            compare(last.body.client, "app");
            return last.body.conversation;
        }

        function test_reports_the_chat_on_screen_and_nothing_otherwise() {
            compare(lastReported(), "");  // the first report, with the window closed
            fakeSession.conversationId = "abc";
            fakeSession.entries.count = 2;
            reporter.open = true;
            compare(lastReported(), "abc");
            verify(reporter.repeat.running);  // repeated while it holds
            fakeSession.finding = true;  // "Find a file" covers the chat
            compare(lastReported(), "");
            fakeSession.finding = false;
            compare(lastReported(), "abc");
            const count = fakeSession.sent.length;
            fakeSession.showingTasks = false;  // no change: nothing new is sent
            compare(fakeSession.sent.length, count);
            reporter.open = false;
            compare(lastReported(), "");
            verify(!reporter.repeat.running);
        }
    }
}
