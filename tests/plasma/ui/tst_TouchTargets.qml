// SPDX-License-Identifier: MIT
// Every control on Happy Bot's main pages is big enough for a finger (Look.qml `touchTarget`; roadmap Phase 27,
// one layout for mouse and touch): Home and its edit mode, a chat, the conversation list, the calendar, Quick
// settings, Tasks, System info, Make a picture, "Find a file" with results, the empty "Search the web" and the
// Fix selected text page, walked with touchTargets.js. Also: the power row names its buttons; a tap on a task's
// words completes it; a tap leaves no tool tip behind; a task gets a due date and reminder without typing them; after a finger's press the field is not focused on its own; and "Fix selected text" is
// reachable from a Home button, not only its keyboard shortcut. The daemon is a recording fake; nothing is sent.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui"
import "touchTargets.js" as Touch

Item {
    id: page
    width: 900
    height: 1400
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }
    function i18np(one, many, count) { return (count === 1 ? one : many).replace("%1", count); }
    function i18nc(context, text, ...values) { return i18n(text, ...values); }
    property var sent: []  // every path the view asked the fake daemon for
    property var posted: []  // every POST, as {path, ...body}

    HappyBot.ResultsView {
        id: view
        heightInGridUnits: 30
        session: HappyBot.AssistantSession {
            id: session
            function request(method, path, body, success, failure) {
                page.sent.push(path);
                if (method === "POST") page.posted.push(Object.assign({path}, body));
                if (path === "/selection?fresh=1") success({ok: true, text: "teh cat", window: "w1", app: "Kate", title: "", terminal: false});
                else if (path.indexOf("/calendar/events") === 0) success({ok: true, set_up: true, events: []});
                else if (path === "/calendar/clocks") success({ok: true, clocks: [], limit: 4});
                else if (path === "/quick-settings") success({ok: true, volume: {percent: 40, muted: false},
                    brightness: {percent: 70}, wifi: {on: true, network: "Home"}, bluetooth: {on: true},
                    dnd: {on: false}, night_light: {on: false},
                    power_profile: {current: "balanced", choices: ["performance", "balanced", "power-saver"]},
                    keyboard: {layouts: [{short: "us", name: "English (US)"}], current: 0}, battery: null});
                else if (path === "/tasks") success({ok: true, tasks: [
                    {id: "t1", text: "Water the plants", done: false, priority: "none", repeat: "none", group: "", parent: ""},
                    {id: "t2", text: "Repot the fern", done: false, priority: "high", repeat: "none", group: "", parent: "t1"}]});
                else if (path === "/pictures") success({ok: true, enabled: true, service: "local", model: "a",
                    local: {model: "a", models: [{id: "a", title: "Model A", edits: true, downloaded: true, fits: true,
                                                  download_gb: 0, about: ""}]}});
                else if (path === "/pictures/make") success({ok: true, state: "idle", pictures: []});
                else if (path === "/web/start") success({ok: true, sites: [{host: "kde.org", title: "KDE", pinned: true},
                    {host: "wikipedia.org", title: "Wikipedia"}], searches: ["plasma widgets"], history: true});
            }
        }
    }

    TestCase {
        name: "TouchTargets"
        when: windowShown

        function init() {
            const tiles = find(view, item => typeof item.stopEditing === "function");
            if (tiles) tiles.stopEditing();
            session.selectionFix.stop();
            view.setInput("");
            session.fileHits = [];
            session.stopFinding();
            view.historyOpen = false;
            session.entries.clear();
            session.history = [];
            session.ui = Object.assign({}, session.ui, {
                start_screen: ["files", "web", "calculate", "help", "calendar", "quick", "tasks", "system", "pictures"],
                start_screen_places: {}, start_field: true, start_model_picker: true, start_greeting: true});
        }

        // Shown and wholly inside the window, so a press lands on it.
        function inWindow(item) {
            return item.visible && item.width > 0 && item.mapToItem(view, 0, 0).y + item.height <= view.height;
        }

        function find(item, test) {
            if (test(item)) return item;
            for (const child of item.children) {
                const found = find(child, test);
                if (found) return found;
            }
            return null;
        }

        function check(where) {
            wait(100);  // let the page lay out
            const small = Touch.tooSmall(view, Look.touchTarget);
            if (small.length)
                console.log(where + ": " + small.join("; "));
            compare(small, [], where);
        }

        function test_pages_data() {
            return [
                {tag: "home", open: () => {}},
                {tag: "chat", open: () => { session.appendEntry("user", "Hello"); session.appendEntry("assistant", "Hi there."); }},
                {tag: "conversation list", open: () => {
                    session.history = [{id: "c1", title: "A chat", updated: 1}, {id: "c2", title: "Another", updated: 2, pinned: true}];
                    view.historyOpen = true;
                }},
                {tag: "calendar", open: () => session.showCalendar()},
                {tag: "quick settings", open: () => session.showQuickSettings()},
                {tag: "tasks", open: () => session.showTasks()},
                {tag: "system info", open: () => session.showSystemInfo()},
                {tag: "make a picture", open: () => session.showPictures("")},
                {tag: "find a file, with results", open: () => {
                    session.startFinding("files");
                    view.setInput("report");
                    session.fileHits = [{kind: "file", title: "Report.odt", location: "/home/user/Report.odt"},
                                        {kind: "folder", title: "Reports", location: "/home/user/Reports"}];
                }},
                {tag: "search the web, empty", open: () => session.startFinding("web")},
                {tag: "home edit mode", open: () => find(view, item => typeof item.startEditing === "function").startEditing()},
                {tag: "fix selected text", open: () => session.startFixing(true)},
            ];
        }
        function test_pages(data) {
            data.open();
            check(data.tag);
        }

        // After a finger's press, Happy Bot does not put the focus in the field on its own (KWin would raise the
        // on-screen keyboard over Home); after a mouse click it does, so typing can start at once.
        function test_a_finger_leaves_the_field_for_a_tap() {
            const field = findChild(view, "assistantSearchField");
            const backTo = by => {
                session.showCalendar();
                const back = findChild(view, "assistantBack");
                tryVerify(() => back.visible && back.width > 0);
                waitForRendering(view);
                view.forceActiveFocus();  // the focus starts away from the field
                verify(!field.activeFocus);
                if (by === "finger") {
                    const touch = touchEvent(back);
                    touch.press(0, back, back.width / 2, back.height / 2).commit();
                    touch.release(0, back, back.width / 2, back.height / 2).commit();
                } else {
                    mouseClick(back);
                }
                tryVerify(() => view.welcomeVisible);
                wait(50);
            };
            backTo("finger");
            verify(view.fingerInput);
            verify(!field.activeFocus);
            backTo("mouse");
            verify(!view.fingerInput);
            tryVerify(() => field.activeFocus);
        }

        // A task with a due date and a reminder, made without typing either (on-screen keyboard, roadmap step 5).
        function test_a_task_dated_and_reminded_without_typing_them() {
            session.showTasks();
            let add = null;
            tryVerify(() => (add = find(view, item => item.text === "New task" && item.visible && typeof item.clicked === "function")) !== null);
            mouseClick(add);
            const title = find(view, item => item.Accessible && item.Accessible.name === "Task" && item.visible
                               && item.hasOwnProperty("cursorPosition"));
            verify(!!title);
            title.text = "Water the fern";
            for (const name of ["taskDue-1", "taskRemind-09:00"]) {
                const button = findChild(view, name);
                tryVerify(() => inWindow(button), 3000);  // the window has grown to the form
                mouseClick(button);
            }
            page.posted = [];
            const saveTask = find(view, item => item.text === "Save task" && item.visible && typeof item.clicked === "function");
            tryVerify(() => inWindow(saveTask), 3000);
            mouseClick(saveTask);
            const tomorrow = Qt.formatDate(new Date(Date.now() + 86400000), "yyyy-MM-dd");
            tryVerify(() => page.posted.some(item => item.action === "create" && item.due === tomorrow && item.reminder === "09:00"));
        }

        // A tap leaves no tool tip behind: Qt counts the touch as a hover that stays after the finger lifts
        // (found with a virtual touchscreen); a mouse still gets its tip.
        function test_a_tap_leaves_no_tool_tip() {
            session.history = [{id: "c1", title: "A chat", updated: 1}];
            const handle = findChild(view, "drawerHandle");
            tryVerify(() => handle.visible && handle.width > 0);
            let tip = null;
            for (const item of handle.data)
                if (item.delay !== undefined && item.text === "Show conversations") tip = item;
            verify(!!tip);
            const touch = touchEvent(handle);
            touch.press(0, handle, handle.width / 2, handle.height / 2).commit();
            touch.release(0, handle, handle.width / 2, handle.height / 2).commit();
            tryVerify(() => view.historyOpen);
            wait(1500);  // past the usual tool tip delay
            verify(!tip.visible, "no tip after a tap");
            verify(tip.afterFinger);
            view.historyOpen = false;
            session.history = [];
        }

        // Nothing sticks out of the window: a chat with the conversation list open, a long title and a long model
        // name, at the default width (found with a virtual touchscreen: the title row's and the bottom row's
        // buttons ran past the window's right edge once they were a fingertip wide).
        function test_a_chat_with_the_list_open_fits_its_window() {
            view.widthInGridUnits = 30;
            session.history = [{id: "c1", title: "If I Buy 4 Seagate ironwolf pro 12 TB drives and put them in raid 5, how much space do I get in the end?", updated: 1}];
            session.conversationId = "c1";
            session.models = [{name: "openai-gpt-6.2-astra", online: true}, {name: "Local"}];
            session.chatModel = "openai-gpt-6.2-astra";
            session.appendEntry("user", "How much space do I get?");
            session.appendEntry("assistant", "About 32.74 TiB.");
            view.historyOpen = true;
            tryVerify(() => view.sidebarVisible && findChild(view, "conversationDrawer").reveal === 1);
            wait(100);
            const out = [];
            const visit = item => {
                if (!item.visible || item.opacity === 0) return;
                if (item.width > 0 && item.height > 0 && (item.hasOwnProperty("text") || typeof item.clicked === "function")) {
                    const box = item.mapToItem(view, 0, 0, item.width, item.height);
                    if (box.x + box.width > view.width + 1 || box.x < -1)
                        out.push((item.objectName || item.text || String(item).split("(")[0]) + " " + Math.round(box.x) + "+" + Math.round(box.width));
                }
                if (!item.clip)
                    for (const child of item.children) visit(child);
            };
            visit(view);
            if (out.length) console.log("OUTSIDE: " + out.join("; "));
            compare(out, []);
            // The input box's buttons stay inside the box.
            const field = findChild(view, "assistantSearchField");
            const fieldBox = field.mapToItem(view, 0, 0, field.width, field.height);
            // The box's buttons sit inside its border, clear of its outline on every side (the maintainer,
            // 2026-12-01: they covered it), yet stay a fingertip tall.
            const attach = findChild(field, "attachFiles");
            const row = attach.parent.mapToItem(view, 0, 0, attach.parent.width, attach.parent.height);
            // At least 2 px in: the border is 1 px, so less would sit on it.
            verify(row.x >= fieldBox.x + 2 && row.x + row.width <= fieldBox.x + fieldBox.width - 2, "inside the box");
            verify(row.y >= fieldBox.y + 2 && row.y + row.height <= fieldBox.y + fieldBox.height - 2, "clear of its border");
            verify(attach.height >= HappyBot.Look.touchTarget - 1);
            verify(field.width >= field.minimumWidth - 1);
            view.historyOpen = false;
            session.entries.clear();
            session.models = [];
            session.chatModel = "";
            session.history = [];
        }

        // The power row names each button under its icon, with a gap, so a finger reads what it presses.
        function test_power_buttons_are_named() {
            session.showQuickSettings();
            const lock = findChild(view, "power-lock");
            tryVerify(() => lock && lock.visible && lock.width > 0);
            compare([lock.text, lock.display], ["Lock", 3]);  // AbstractButton.TextUnderIcon
            const sleep = findChild(view, "power-suspend");
            verify(sleep.mapToItem(null, 0, 0).x >= lock.mapToItem(null, lock.width, 0).x + 1);
        }

        // A tap on a task's words completes it, not only on its small box.
        function test_tapping_a_tasks_text_completes_it() {
            session.showTasks();
            let words = null;
            tryVerify(() => (words = find(view, item => item.text === "Water the plants" && item.visible)) !== null);
            page.posted = [];
            mouseClick(words);
            tryVerify(() => page.posted.some(item => item.path === "/tasks" && item.action === "complete" && item.id === "t1"));
        }

        // "Fix selected text" without its keyboard shortcut: a Home button reads the selection now.
        function test_fix_selected_text_from_home() {
            session.ui = Object.assign({}, session.ui, {start_screen: ["files", "fix"]});
            page.sent = [];
            const button = findChild(view, "startTile-fix");
            tryVerify(() => button && button.visible && button.width > 0);
            compare(button.text, "Rewrite selected text");
            verify(button.Accessible.description.includes("highlight in another app"));
            mouseClick(button);
            tryVerify(() => page.sent.indexOf("/selection?fresh=1") >= 0);
            verify(view.fixVisible);
            const mascot = view.useRobotMascot;
            const ui = session.ui;
            try {
                session.ui = Object.assign({}, ui, {robot_style: "orbit"});
                view.useRobotMascot = true;
                const grammar = find(view, item => item.text === "Fix grammar" && item.visible);
                verify(!!grammar);
                view.useRobotMascot = false;
                mouseClick(grammar);
                verify(page.sent.includes("/selection/rewrite"));
                session.selectionFix.fixing = {text: ""};
                tryVerify(() => !!find(view, item => item.visible && typeof item.text === "string"
                    && item.text.startsWith("Highlight a sentence in another app")));
            } finally {
                view.useRobotMascot = mascot;
                session.ui = ui;
                session.selectionFix.stop();
            }
        }
    }
}
