/* SPDX-License-Identifier: MIT */

import QtQuick

/**
 * Tells the daemon which conversation this Happy Bot window has on screen (`POST /chat/viewing`,
 * src/happy_bot/chat_view.py), so a long request that finishes while its chat is being read ends with only
 * the completion sound, not a desktop notification over the answer (the maintainer, 2026-11-30).
 *
 * A chat counts as on screen while the window is `open` and shows that conversation: not the start screen,
 * a finder, Tasks, Make a picture or System info. The report is sent when that changes and repeated every
 * minute while a chat is shown (the daemon forgets a report after 150 s, so a window that vanished
 * without saying so soon stops counting). main.qml creates one, with `client` "app" for the app and
 * "panel" for the panel widget. Failures are ignored: at worst a notification shows.
 */
QtObject {
    id: reporter
    required property var session  // AssistantSession.qml
    required property string client  // "app" or "panel"
    property bool open: false

    readonly property string shown: open && session.conversationId && !session.finding && !session.chatParked
        && !session.showingTasks && !session.showingPictures && !session.showingSystem
        && session.entries.count > 0 ? session.conversationId : ""
    property string sent: "-"  // what the daemon last heard; "-" before the first report

    function report() {
        const conversation = reporter.shown;
        reporter.sent = conversation;
        reporter.session.request("POST", "/chat/viewing", { client: reporter.client, conversation },
                                 () => {}, () => {});
    }

    onShownChanged: {
        if (reporter.shown !== reporter.sent) reporter.report();
    }
    Component.onCompleted: reporter.report()

    property Timer repeat: Timer {
        interval: 60000
        repeat: true
        running: reporter.shown !== ""
        onTriggered: reporter.report()
    }
}
