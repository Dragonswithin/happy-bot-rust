// SPDX-License-Identifier: MIT
// ResultsView.qml's height: the start screen (with every button), the calendar, the quick settings, Make a
// picture, Tasks and System info fit their content even past the height setting, so they need no scroll bar
// (the maintainer, 2026-11-30 and 2026-12-01), while an article keeps the height setting. The daemon is a recording fake; nothing is sent.
import QtQuick
import QtTest
import org.kde.kirigami as Kirigami
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    id: page
    width: 800
    height: 1000
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }
    function i18np(one, many, count) { return count === 1 ? one : many; }
    function i18nc(context, text) { return text; }

    HappyBot.ResultsView {
        id: view
        heightInGridUnits: 16  // smaller than any of the pages below
        session: HappyBot.AssistantSession {
            id: session
            function request(method, path, body, success, failure) {
                if (path.indexOf("/calendar/events") === 0) success({ok: true, set_up: true, events: []});
                else if (path === "/calendar/clocks") success({ok: true, clocks: [], limit: 4});
                else if (path === "/quick-settings") success({ok: true, volume: {percent: 40, muted: false},
                    brightness: {percent: 70}, wifi: {on: true, network: "Home"}, bluetooth: {on: true},
                    dnd: {on: false}, night_light: {on: false},
                    power_profile: {current: "balanced", choices: ["performance", "balanced", "power-saver"]},
                    keyboard: {layouts: [{short: "us", name: "English (US)"}], current: 0}, battery: null});
                else if (path === "/pictures") success({ok: true, enabled: true, service: "local", model: "a",
                    local: {model: "a", models: [{id: "a", title: "Model A", edits: true, downloaded: true, fits: true,
                                                  download_gb: 0, about: "A model."}]}});
                else if (path === "/pictures/make") success({ok: true, state: "idle", pictures: []});
                else if (path === "/tasks") success({ok: true, tasks: Array.from({length: 20}, (_, n) => ({
                    id: "t" + n, text: "Task " + n, done: false, priority: "none", repeat: "none", group: "", parent: ""}))});
            }
        }
    }

    Component {
        id: freshView
        HappyBot.ResultsView {
            session: HappyBot.AssistantSession {
                function request(method, path, body, success, failure) {}
            }
        }
    }

    TestCase {
        name: "FitToContent"
        when: windowShown

        function init() {
            session.stopFinding();
            session.ui = Object.assign({}, session.ui, {
                start_screen: ["files", "web", "calculate", "help", "calendar", "quick", "tasks", "system", "pictures"],
                start_screen_places: {}, start_field: true, start_model_picker: true, start_greeting: true});
        }

        // A listener for a signal its target does not have (one moved to another object) only warns: fail on it.
        function test_every_listener_matches_a_signal() {
            failOnWarning(/no signal of the target matches/);
            const fresh = createTemporaryObject(freshView, page);
            verify(fresh);
            fresh.session.reader.open("Moon", "Moon", "wiki");
            wait(50);
        }

        function test_the_start_screen_and_its_pages_fit_their_content_data() {
            return [{tag: "start screen", open: () => {}},
                    {tag: "calendar", open: () => session.showCalendar()},
                    {tag: "quick settings", open: () => session.showQuickSettings()}];
        }
        function test_the_start_screen_and_its_pages_fit_their_content(data) {
            data.open();
            verify(view.fitsContent);
            tryVerify(() => view.naturalHeight > view.maximumHeight);  // more than the height setting allows
            tryVerify(() => view.height >= Math.min(view.fitLimit, Math.round(view.naturalHeight)) - 1);
            verify(view.height > view.maximumHeight);
            verify(view.height <= view.fitLimit);
        }

        // The drawer follows the window frame on three sides. Its right edge meets the page boundary.
        function test_the_open_list_runs_the_windows_height_data() {
            return [{tag: "start screen, field at the top", chat: false, fieldAtBottom: false},
                    {tag: "start screen, field at the bottom", chat: false, fieldAtBottom: true},
                    {tag: "chat with Back", chat: true, fieldAtBottom: false}];
        }
        function test_the_open_list_runs_the_windows_height(data) {
            session.history = [{id: "c1", title: "A chat", updated: 1}];
            if (data.chat) session.appendEntry("user", "Hello");
            view.fieldAtBottom = data.fieldAtBottom;
            view.historyOpen = true;
            const drawer = findChild(view, "conversationDrawer");
            tryVerify(() => drawer.visible && drawer.reveal === 1);
            const edge = view.border.width + view.drawerGap;
            const topLeft = drawer.mapToItem(view, 0, 0);
            const bottomRight = drawer.mapToItem(view, drawer.width, drawer.height);
            compare(Math.round(topLeft.x), edge);
            compare(Math.round(topLeft.y), edge);
            tryVerify(() => Math.round(drawer.mapToItem(view, 0, drawer.height).y) === Math.round(view.height - edge));
            compare(Math.round(bottomRight.x), view.sidebarShownWidth);
            compare(drawer.radius, view.drawerRadius);
            compare(drawer.radius + edge, view.radius);
            // Nothing else sits over it.
            const heading = findChild(view, "viewHeading");
            verify(heading.mapToItem(view, 0, 0).x > view.sidebarShownWidth);
            const field = findChild(view, "assistantSearchField");
            verify(field.mapToItem(view, 0, 0).x > view.sidebarShownWidth);
            if (data.chat) {
                const back = findChild(view, "assistantBack");
                tryVerify(() => back.visible);
                verify(back.mapToItem(view, 0, 0).x > view.sidebarShownWidth);
            }
            view.historyOpen = false;
            view.fieldAtBottom = false;
            session.entries.clear();
        }

        // Back at the bottom and the title row's buttons keep the same gap from the window's edges (the maintainer,
        // 2026-11-30: Back sat almost on the edge).
        function test_one_gap_from_the_windows_edges() {
            session.showCalendar();
            const back = findChild(view, "assistantBack");
            tryVerify(() => back.visible && back.width > 0);
            const bottomGap = () => Math.round(view.height - (back.mapToItem(view, 0, 0).y + back.height));
            tryVerify(() => bottomGap() === view.inset, 2000, "Back's gap from the bottom edge: " + bottomGap());
            compare(Math.round(back.mapToItem(view, 0, 0).x), view.inset);
            const close = findChild(view, "assistantClose");
            const closePos = close.mapToItem(view, 0, 0);
            compare(Math.round(view.width - (closePos.x + close.width)), view.inset);
            verify(closePos.y >= view.inset);
        }

        // The power buttons are only in the quick settings, not on the start screen (the maintainer, 2026-11-30).
        function test_power_buttons_only_in_quick_settings() {
            // Every "power-lock" in the window (the quick settings page is built, hidden), shown or not.
            function shownLocks(item) {
                let count = item.objectName === "power-lock" && item.visible ? 1 : 0;
                for (const child of item.children) count += shownLocks(child);
                return count;
            }
            tryCompare(view, "welcomeVisible", true);
            compare(shownLocks(view), 0);
            session.showQuickSettings();
            tryVerify(() => shownLocks(view) === 1);
        }

        // The greeting shows by default and stays hidden once hidden in edit mode (`ui.start_greeting`); Escape
        // ends edit mode before it closes anything.
        function test_the_greeting_follows_its_setting_and_escape_ends_edit_mode() {
            const greeting = findChild(view, "startGreeting");
            verify(greeting.visible);
            session.ui = Object.assign({}, session.ui, {start_greeting: false});
            verify(!greeting.visible);
            session.ui = Object.assign({}, session.ui, {start_greeting: true});
            verify(greeting.visible);
            const welcome = findChild(view, "assistantWelcome");
            findChild(view, "startTile-files").pressAndHold();
            verify(welcome.editing);
            findChild(view, "assistantSearchField").forceActiveFocus();
            keyClick(Qt.Key_Escape);
            verify(!welcome.editing);
        }

        // Home's width fits the columns its cards use, as its height fits, except in edit mode.
        function test_home_is_only_as_wide_as_its_cards() {
            const welcome = findChild(view, "assistantWelcome");
            compare(view.width, view.setWidth);  // four columns in use
            session.ui = Object.assign({}, session.ui, {start_screen: ["files", "web", "calendar"], start_field: false,
                start_screen_places: {files: [0, 0, 1, 1], web: [1, 0, 1, 1], calendar: [0, 1, 2, 1]}});
            tryVerify(() => view.width < view.setWidth);
            compare(view.width, Math.max(view.narrowestHome, Math.ceil(welcome.usedWidth + view.homeChrome)));
            const files = findChild(view, "startTile-files");
            tryCompare(files, "width", (view.setWidth - view.homeChrome - 3 * Kirigami.Units.largeSpacing) / 4);  // full-size cells
            files.pressAndHold();  // edit mode: the whole grid
            tryCompare(view, "width", view.setWidth);
            // ... inside the window, with the edit bar's controls: nothing runs off its right edge.
            const grid = findChild(view, "welcomeShortcuts");
            const right = item => item.mapToItem(view, item.width, 0).x;
            tryVerify(() => right(grid) <= view.width - view.inset + 0.5);
            verify(right(findChild(view, "startEditDone")) <= view.width - view.inset + 0.5);
            welcome.stopEditing();
            tryVerify(() => view.width < view.setWidth);
            const narrow = view.width;
            view.setInput("12*3");  // typing: what it is shows over the cards, so the width stays
            wait(50);
            compare(view.width, narrow);
            view.setInput("");
            session.ui = Object.assign({}, session.ui, {start_screen_places: {}});
            tryVerify(() => view.width < view.setWidth);  // three buttons in a row: three columns
            session.ui = Object.assign({}, session.ui, {start_screen: ["files", "web", "calendar", "help"]});
            tryCompare(view, "width", view.setWidth);
        }

        function test_tall_window_setting_fits_this_screen() {
            const previous = view.heightInGridUnits;
            try {
                view.heightInGridUnits = 50;
                session.startFinding("files");
                tryCompare(view, "height", Math.min(50 * Kirigami.Units.gridUnit,
                    view.Screen.height - 4 * Kirigami.Units.gridUnit));
            } finally {
                session.stopFinding();
                view.heightInGridUnits = previous;
            }
        }

        function test_scrolled_home_edit_grid_fits_its_viewport() {
            const files = findChild(view, "startTile-files");
            session.history = [{id: "c1", title: "A chat", updated: 1}];
            files.pressAndHold();
            const welcome = findChild(view, "assistantWelcome");
            try {
                const grid = findChild(welcome, "welcomeShortcuts");
                tryVerify(() => grid.width > 0 && grid.width <= welcome.width + 1);
            } finally {
                welcome.stopEditing();
                session.history = [];
            }
        }

        // Home's input box is a card on its grid: the box itself moves into it and the band at the edge closes;
        // hidden, the band opens once the user types; the model choice can be switched off on Home only.
        function test_the_input_box_card_the_tucked_box_and_the_model_choice() {
            session.models = [{name: "Local"}, {name: "Hosted", online: true}];
            const composer = findChild(view, "assistantComposer");
            const field = findChild(view, "assistantSearchField");
            const picker = findChild(view, "chatModelPicker");
            tryCompare(composer.parent, "objectName", "homeFieldSlot");
            // Its row no taller than the box was at the window's edge.
            const card = findChild(view, "startTile-field");
            tryVerify(() => card.height < findChild(view, "startTile-files").height);
            verify(card.height <= composer.implicitHeight + 2 * view.inset);
            compare(findChild(view, "startTile-field").visible, true);
            tryVerify(() => field.activeFocus);
            verify(picker.visible);
            // Hidden: the band is closed, but typing goes in and opens it.
            session.ui = Object.assign({}, session.ui, {start_field: false});
            tryVerify(() => composer.parent.objectName !== "homeFieldSlot");
            const band = composer.parent;
            compare(band.height, 0);
            view.focusInput();
            keyClick(Qt.Key_H);
            compare(view.inputText, "h");
            tryVerify(() => band.height > 0);
            view.setInput("");
            tryCompare(band, "height", 0);
            // In edit mode the hidden box stays closed (it is listed under "Add to Home"), typed text or not.
            const welcome = findChild(view, "assistantWelcome");
            findChild(view, "startTile-files").pressAndHold();
            verify(welcome.editing);
            wait(50);
            compare(band.height, 0);
            view.setInput("h");
            wait(50);
            compare(band.height, 0);
            welcome.stopEditing();
            tryVerify(() => band.height > 0);
            view.setInput("");
            tryCompare(band, "height", 0);
            // The model choice: off on Home, still in a chat.
            // The context meter shows on Home once a model has reported how much of its context is used.
            session.models = [{name: "Local", context_window: 4096}, {name: "Hosted", online: true}];
            session.applyEvent({type: "context_usage", model: "Local", used: 800, estimated: true});
            const meter = findChild(view, "assistantContextMeter");
            tryVerify(() => meter.visible);
            session.ui = Object.assign({}, session.ui, {start_field: true, start_model_picker: false});
            tryVerify(() => !picker.visible);
            verify(!meter.visible);  // goes with it
            session.appendEntry("user", "Hello");
            tryVerify(() => picker.visible);
            tryVerify(() => meter.visible);
            tryVerify(() => composer.parent.objectName !== "homeFieldSlot");  // a chat: back at the edge
            session.entries.clear();
            session.models = [];
            session.ui = Object.assign({}, session.ui, {start_model_picker: true});
        }

        // Make a picture grows and shrinks with what it shows instead of scrolling (the maintainer, 2026-12-01).
        function test_make_a_picture_fits_its_content() {
            session.showPictures("");
            const pictures = findChild(view, "assistantPictures");
            tryVerify(() => pictures.ready && findChild(pictures, "pictureModel").visible);
            verify(view.fitsContent);
            tryVerify(() => Math.abs(view.height - Math.min(view.fitLimit, Math.round(view.naturalHeight))) <= 1);
            const before = view.height;
            pictures.editing = [String(Qt.resolvedUrl("../plasmoid/io.github.dragonswithin.happybot/contents/images/happy-bot.svg"))
                .replace(/^file:\/\//, "")];
            tryVerify(() => findChild(pictures, "pictureEditPreview").visible);
            tryVerify(() => view.height > before);  // the preview made it taller, not a scroll bar
            verify(view.height > view.maximumHeight);
            pictures.editing = [];
            session.stopFinding();
        }

        // Tasks and System info fit what they show (the maintainer, 2026-12-01).
        function test_tasks_and_system_info_fit_their_content_data() {
            return [{tag: "tasks", open: () => session.showTasks(), tall: true},  // 20 tasks: past the height setting
                    {tag: "system info", open: () => session.showSystemInfo(), tall: false}];
        }
        function test_tasks_and_system_info_fit_their_content(data) {
            data.open();
            verify(view.fitsContent);
            tryVerify(() => Math.abs(view.height - Math.min(view.fitLimit, Math.round(view.naturalHeight))) <= 1);
            if (data.tall) tryVerify(() => view.height > view.maximumHeight);
            session.stopFinding();
        }

        function test_other_pages_keep_the_height_setting() {
            session.reader.open("Moon", "Moon", "wiki");
            verify(!view.fitsContent);
            tryCompare(view, "height", view.maximumHeight);
            session.reader.close();
        }
    }
}
