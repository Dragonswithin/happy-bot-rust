// SPDX-License-Identifier: MIT
/*
 * What each place in the floating Happy Bot looks up as the user types (asked for by the maintainer
 * 2026-11-30: maths felt out of place in "Find a file"). ResultsView.qml with AssistantSession.qml and
 * a recording `request` stand in for the daemon; nothing is sent anywhere.
 *
 * - The start screen's "Calculate" tile opens the "calculate" finder: `/quick?scope=calculate` only, no
 *   file, document or photo search; an answer chosen there is listed first the next time it is empty
 *   (`recentAnswers`).
 * - "Find a file" asks `/quick?scope=files` (no answers, characters or instant commands) and searches
 *   photos only when the text asks for them (`Look.asksForPhotos`).
 * - On the start screen the text is looked up as it is typed (`matchStart`, `/quick?scope=start`): an
 *   instant command gets the "Enter does this now" line (StartMatchPanel.qml `startCommand`, beside the input
 *   box; a web address's line has a "Search" button that does what Enter does, for a finger), and an answer or characters show there at once, each copied with a click, and matching
 *   applications, each started with a click. What Enter does (run the command, open the Calculate page,
 *   start an application, or ask) is main.qml's, checked live.
 */
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 800
    height: 700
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
                requests.push({ method, path, body, success, failure });
            }
        }
    }

    SignalSpy { id: activated; target: view; signalName: "resultActivated" }
    SignalSpy { id: accepts; target: view; signalName: "accepted" }

    TestCase {
        name: "CalculateFinder"
        when: windowShown

        function requestsStarting(prefix) { return session.requests.filter(req => req.path.startsWith(prefix)); }
        function latest(path) {
            const found = session.requests.filter(req => req.path === path);
            verify(found.length > 0, "Expected a request for " + path);
            return found[found.length - 1];
        }
        function findTile(label) {
            const grid = findChild(view, "welcomeShortcuts");
            for (const child of grid.children)
                if (child.text === label) return child;
            return null;
        }

        function init() {
            session.stopFinding();
            session.requests = [];
            session.recentAnswers = [];
            session.startMatch = null;
            session.photosReady = true;
            session.ui = Object.assign({}, session.ui, {start_screen_places: {}});
            view.setInput("");
        }

        function test_chat_tool_summaries_follow_the_stream_and_replay() {
            const oldUi = session.ui, oldMascot = view.useRobotMascot;
            const call = {type: "tool_call", id: "mail", name: "read_mail", summary: "Read the booking email"};
            const result = {type: "tool_result", id: "mail", ok: true, show_text: true,
                            text: "No files were attached to this message."};
            try {
                session.ui = Object.assign({}, oldUi, {robot_style: "orbit"});
                view.useRobotMascot = true;
                session.chatParked = false;
                session.entries.clear();
                session.applyEvent(call);
                session.applyEvent(result);
                session.applyEvent({type: "done", stop: "answered", actions: []});
                tryVerify(() => findChild(view, "toolResultSummary")?.visible === true);
                compare(findChild(view, "toolResultSummary").text, result.text);
                compare(findChild(view, "toolResultSummary").textFormat, Text.PlainText);
                view.useRobotMascot = false;
                session.openConversation("tool-receipts-test");
                latest("/conversation?id=tool-receipts-test").success({
                    id: "tool-receipts-test", title: "Booking", events: [call, result]
                });
                tryVerify(() => findChild(view, "toolResultSummary")?.visible === true);
                compare(findChild(view, "toolResultSummary").text, result.text);
                session.replay([call, {type: "tool_result", id: "mail", ok: true, text: "old technical output"}]);
                compare(session.entries.get(0).detail, "");
                tryVerify(() => !findChild(view, "toolResultSummary")?.visible);
            } finally {
                session.entries.clear();
                session.conversationId = "";
                session.ui = oldUi;
                view.useRobotMascot = oldMascot;
            }
        }

        function test_calendar_tile_includes_a_trip_return_day_and_excludes_the_next_event() {
            const originalUi = session.ui, originalMascot = view.useRobotMascot;
            try {
                session.ui = Object.assign({}, originalUi, {start_screen: ["calendar"], robot_style: "orbit"});
                view.useRobotMascot = true;
                const tile = findChild(view, "startTile-calendar");
                verify(tile && tile.visible);
                tile.clicked();
                tryCompare(view, "calendarVisible", true);

                const today = new Date(), year = today.getFullYear(), month = today.getMonth();
                const day = offset => Qt.formatDate(new Date(year, month, offset), "yyyy-MM-dd");
                // Departure is the previous month's last day. Return is day 2. A separate event starts on day 3.
                const events = [
                    {title: "Island trip", start: day(0), end: day(3), all_day: true, location: "", id: "/trip.ics"},
                    {title: "Next appointment", start: day(3), end: day(4), all_day: true, location: "", id: "/next.ics"}
                ];
                function reply() {
                    const reads = requestsStarting("/calendar/events");
                    verify(reads.length > 0);
                    reads.forEach(req => req.success({ok: true, set_up: true, events}));
                }
                reply();
                const rows = findChild(view, "calendarDayEvents");
                const back = findChild(view, "calendarDay-" + day(2));
                verify(back.busy);
                back.clicked();
                compare(rows.model.map(event => event.title), ["Island trip"]);
                const calendar = back.themeOwner;
                compare(calendar.nativeLook, false);
                compare(calendar.accent, view.accent);

                view.useRobotMascot = false;
                tryCompare(calendar, "nativeLook", true);
                const next = findChild(view, "calendarDay-" + day(3));
                next.clicked();
                compare(rows.model.map(event => event.title), ["Next appointment"]);
                verify(!findChild(view, "calendarDay-" + day(4)).busy);

                findChild(view, "previousMonth").clicked();
                reply();
                const departure = findChild(view, "calendarDay-" + day(0));
                verify(departure.busy);
                departure.clicked();
                compare(rows.model.map(event => event.title), ["Island trip"]);
            } finally {
                session.stopFinding();
                session.ui = originalUi;
                view.useRobotMascot = originalMascot;
            }
        }

        function test_the_calculate_tile_opens_a_page_of_answers_only() {
            session.ui = Object.assign({}, session.ui, { start_screen: ["files", "web", "calculate", "help"] });
            const tile = findTile("Calculate");
            verify(tile, "the start screen offers Calculate");
            tile.clicked();
            compare(session.finder, "calculate");
            const answer = { kind: "quick", title: "= 42", subtitle: "6*7", icon: "accessories-calculator",
                             action: { type: "copy", target: "42" } };
            session.search("6*7");
            compare(requestsStarting("/search").length, 0);  // no file, document or web search
            compare(requestsStarting("/photos").length, 0);
            verify(session.searching);
            latest("/quick?scope=calculate&q=" + encodeURIComponent("6*7")).success({ results: [answer] });
            verify(!session.searching);  // the one reply is all there is
            compare(session.hits.length, 1);
            compare(HappyBot.Look.hitGroup(session.hits[0]), "answer");
            session.activateQuick(session.hits[0]);
            compare(latest("/quick/activate").body.action, answer.action);  // copied
            session.activateQuick(session.hits[0]);  // the same answer again is listed once
            compare(session.recentAnswers.length, 1);
            view.setInput("");
            session.showRecent();
            verify(session.showingRecent);
            compare(session.hits.map(hit => hit.action.target), ["42"]);
            compare(HappyBot.Look.hitGroupTitle("answer", true), "Recent answers");
        }

        function test_find_a_file_leaves_answers_out_and_photos_unless_asked() {
            session.startFinding("files");
            session.search("dog vaccination");
            verify(requestsStarting("/quick?scope=files&q=").length === 1);
            compare(requestsStarting("/photos/search").length, 0);  // no photo word: no photo search
            session.search("pictures of the dog");
            compare(requestsStarting("/photos/search").length, 1);
            verify(HappyBot.Look.asksForPhotos("my Selfies from 2019"));
            verify(HappyBot.Look.asksForPhotos("videos last summer"));
            verify(!HappyBot.Look.asksForPhotos("photography invoice"));
        }

        function test_the_start_screen_shows_an_answer_as_it_is_typed_and_copies_it() {
            verify(session.onStartScreen);
            const size = Qt.size(view.width, view.height);
            view.setInput("12*7+3");
            let found = null;
            session.matchStart("12*7+3", result => found = result);
            const answer = { kind: "quick", title: "= 87", subtitle: "12*7+3", icon: "accessories-calculator",
                             action: { type: "copy", target: "87" } };
            const euro = { kind: "quick", title: "Euro sign", subtitle: "U+20AC · Enter copies it", icon: "",
                           action: { type: "character", target: "€" } };
            latest("/quick?scope=start&q=" + encodeURIComponent("12*7+3")).success({ results: [answer, euro] });
            compare(found.command, null);
            compare(found.answers.length, 2);
            const row = findChild(view, "startAnswer-0");
            tryVerify(() => row && row.visible);
            // Beside the input box, over the cards: the window keeps its size.
            const panel = findChild(view, "startMatchPanel");
            const field = findChild(view, "assistantSearchField");
            // Right under (or over) the box, wherever the box is, and following it when it moves.
            const attached = () => {
                const top = field.mapToItem(view, 0, 0).y, bottom = field.mapToItem(view, 0, field.height).y;
                return (Math.abs(panel.y - bottom) < view.inset || Math.abs(panel.y + panel.height - top) < view.inset)
                    && panel.y >= 0 && panel.y + panel.height <= view.height;
            };
            tryVerify(attached);
            session.ui = Object.assign({}, session.ui, {start_screen_places: {field: [0, 2, 4, 1]}});
            tryVerify(() => field.mapToItem(view, 0, 0).y > view.height / 3);
            tryVerify(attached);
            compare(row.Accessible.name, "= 87. Tap or click to copy.");
            verify(!findChild(view, "startCommand").visible);  // an answer, not a command
            row.clicked();
            compare(latest("/quick/activate").body.action, answer.action);  // copied
            compare(findChild(row, "startAnswerHint").text, "Copied");
            compare(Qt.size(view.width, view.height), size);  // typing and its answers did not resize the window
            compare(session.recentAnswers[0].action.target, "87");  // and listed on the Calculate page
            view.setInput("12*7+3 and something else");
            tryVerify(() => !findChild(view, "startAnswer-0"));  // only for the text it answered
        }

        function test_the_start_screen_lists_matching_applications_to_start() {
            view.setInput("firef");
            session.matchStart("firef");
            const firefox = { kind: "quick", title: "Firefox", subtitle: "Application · Web Browser", icon: "firefox",
                              action: { type: "launch", target: "/usr/share/applications/firefox.desktop" } };
            latest("/quick?scope=start&q=firef").success({ results: [firefox] });
            compare(session.startMatch.apps.length, 1);
            const row = findChild(view, "startApp-0");
            tryVerify(() => row && row.visible);
            compare(row.Accessible.name, "Open Firefox");
            verify(!findChild(view, "startAnswer-0"));  // an application, not an answer
            activated.clear();
            row.clicked();
            compare(activated.count, 1);  // started as from "Find a file" (main.qml openHit)
            compare(activated.signalArguments[0][0].action.target, firefox.action.target);
            compare(view.inputText, "");
        }

        // A web address says, beside the input box, that Enter searches the web for it (main.qml `openWebSearch`).
        function test_a_web_address_says_enter_searches_the_web() {
            const line = findChild(view, "startWebAddress");
            verify(!line.visible);
            view.setInput("github.com");
            tryVerify(() => line.visible);
            compare(line.Accessible.name, "Enter searches the web for github.com");
            verify(findChild(view, "startMatchPanel").visible);
            // Its "Search" button does what Enter does, for a finger (roadmap Phase 27).
            const go = findChild(view, "startWebAddressGo");
            tryVerify(() => go.visible && go.width > 0);
            accepts.clear();
            const panel = findChild(view, "startMatchPanel");
            tryVerify(() => panel.height >= go.height);  // laid out round its button before it is pressed
            mouseClick(go);
            compare(accepts.count, 1);
            compare(accepts.signalArguments[0][0], "github.com");
            view.setInput("tell me about github.com");
            tryVerify(() => !line.visible);
        }

        function test_the_start_screen_says_when_enter_runs_an_instant_command() {
            verify(session.onStartScreen);
            const line = findChild(view, "startCommand");
            verify(!line.visible);
            view.setInput("timer 5m");
            let answered = undefined;
            session.matchStart("timer 5m", found => answered = found.command);
            const timer = { kind: "quick", title: "Start a timer for 5 minutes", subtitle: "Command · Press Enter to do it",
                            icon: "chronometer", action: { type: "command", target: "timer 5m" } };
            latest("/quick?scope=start&q=" + encodeURIComponent("timer 5m")).success({ results: [timer] });
            compare(answered.title, timer.title);
            tryVerify(() => line.visible);
            compare(line.Accessible.name, "Enter does this now: Start a timer for 5 minutes");
            view.setInput("timer 5m and tell me a joke");  // the line is only for the text it matched
            tryVerify(() => !line.visible);
            session.matchStart("what is a timer", found => answered = found.command);
            latest("/quick?scope=start&q=" + encodeURIComponent("what is a timer")).success({ results: [] });
            compare(answered, null);
            compare(session.startMatch, null);
            session.startFinding("files");
            verify(!session.onStartScreen);  // a finder is not the start screen
        }
    }
}
