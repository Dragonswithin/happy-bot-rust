// SPDX-License-Identifier: MIT
// The daemon names the features a system does not have yet (`missing` in /health; today only on
// Windows). No page may offer one of them: the wizard's steps and Settings' list of them, Home's
// buttons, the tool permissions and the notification choices leave it out, and so do the parts of
// pages about commands, tool programs and servers of its own. Without `missing`, as on
// Linux, everything is offered. The daemon is a stand-in that answers nothing.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 1400
    function i18n(text) { return text; }
    function i18np(one, many, n) { return n === 1 ? one : many; }

    QtObject {
        id: store
        property var settings: ({ui: {}, tool_servers: {}, approval_policy: "danger", agent: {app_context: "local", local_only: false,
            notify_after_seconds: 60, max_steps: 20, command_timeout_seconds: 60, disabled_tool_groups: [],
            instructions: "", terminal: ""}})
        property var terminals: []
        property string suggestedInstructions: ""
        property var client: ({request: function(method, path, body, ok) {
            if (path === "/settings") ok({settings: store.settings});
        }})
        function report() {}
        function save() {}
    }
    QtObject {
        id: daemon
        property var missing: []
        property var ui: ({})
        property bool libraryReady: false
        function request() {}
        function refreshStatus() {}
    }
    HappyBot.SetupOverview { id: overview; width: parent.width; page: store }
    HappyBot.SetupBehavior { id: behaviour; width: parent.width; page: store }
    HappyBot.AssistantWelcome { id: welcome; width: parent.width; height: 600; assistantIcon: ""; accent: "#3daee9"; missing: daemon.missing }
    HappyBot.HomeSetup { id: home; width: parent.width; page: store }
    HappyBot.PimSetup { id: pim; width: parent.width; page: store }
    HappyBot.AddToolServer { id: server; width: parent.width; page: store }
    HappyBot.ConfigNotifications { id: notifications; width: parent.width; height: 800; client: store.client }
    HappyBot.FirstRunSetup {
        id: wizard
        width: parent.width; height: 800
        nativeLook: true; wizardAccent: "#3daee9"; session: daemon
    }

    TestCase {
        name: "MissingFeatures"
        when: windowShown

        function leaveOut(ids) {
            daemon.missing = ids;
            HappyBot.SharedUiPreferences.missing = ids;
        }
        function cleanup() { leaveOut([]); }
        function ids(list) { return list.map(item => item.id || item.name); }

        function test_everything_is_offered_when_nothing_is_missing() {
            compare(wizard.features.length, 12);
            verify(!wizard.storageComplete);  // chosen by the user first
            for (const id of ["voice", "photos"]) verify(findChild(overview, "openSetupStep-" + id));
            for (const id of ["quick", "system", "fix"]) verify(ids(welcome.catalog).includes(id));
            compare(behaviour.groups.length, 11);
            verify(behaviour.typingOffered);
            tryVerify(() => findChild(notifications, "mascot_nudges").visible);
        }

        function test_a_missing_feature_is_offered_nowhere() {
            leaveOut(["storage", "voice", "photos", "quick", "system", "fix", "shell", "gui"]);
            compare(ids(wizard.features),
                    ["chat", "speech", "files", "web", "library", "pictures", "office", "pim", "home"]);
            verify(wizard.storageComplete);  // no step could complete it, so the others are not locked behind it
            for (const id of ["voice", "photos"]) verify(!findChild(overview, "openSetupStep-" + id));
            verify(findChild(overview, "openSetupStep-chat"));
            compare(ids(welcome.catalog),
                    ["field", "files", "web", "calculate", "help", "calendar", "tasks", "pictures", "mascot"]);
            verify(!ids(behaviour.groups).includes("gui"));
            // Without the page about sensors, its group of tools still has some.
            for (const id of ["files", "system"]) verify(ids(behaviour.groups).includes(id));
            verify(!behaviour.typingOffered);
            verify(!findChild(notifications, "mascot_nudges").visible);
            verify(!findChild(notifications, "notify_temperature").visible);
            tryVerify(() => findChild(notifications, "notifyWhenDone").visible);
        }

        function test_pages_leave_out_the_parts_that_are_missing() {
            home.info = {ready: false};
            pim.info = {dav: {ready: false}, mail: {ready: false}, radicale: {in_use: false, job: {state: "idle"}}};
            findChild(server, "serverName").text = "notes";
            const command = findChild(server, "serverCommand");
            const connect = findChild(server, "serverConnect");
            const parts = [[home, "homeOwnOffer"], [pim, "radicalePanel"],
                [behaviour, "commandTimePresets"], [behaviour, "terminalChoice"], [behaviour, "loadPlugins"]];
            command.text = "npx some-server";
            for (const [page, part] of parts) tryVerify(() => findChild(page, part).visible, 1000, part);
            verify(connect.enabled);
            leaveOut(["shell", "programs", "plugins", "own_home", "own_calendar"]);
            for (const [page, part] of parts) tryVerify(() => !findChild(page, part).visible, 1000, part);
            // Only a server with a web address can be added.
            verify(!connect.enabled);
            command.text = "https://example.com/mcp";
            verify(connect.enabled);
            // An existing Home Assistant or calendar can still be connected.
            verify(findChild(pim, "davChange").visible);
        }

        // The forms inside a step ask the shared preferences, which the wizard has to fill.
        function test_the_wizard_tells_its_steps_what_is_missing() {
            daemon.missing = ["own_home", "bookmarks"];
            compare(HappyBot.SharedUiPreferences.missing, daemon.missing);
        }

        function test_a_group_names_only_what_it_has() {
            const label = () => behaviour.groups.find(group => group.name === "system").label;
            compare(label(), "Change sound, network, Bluetooth, displays, appearance and power");
            leaveOut(["network"]);
            compare(label(), "Change sound and displays, control media players, lock or shut down the computer");
        }

        function test_commands_and_tool_programs_work_without_a_terminal_or_plugins() {
            const label = () => behaviour.groups.find(group => group.name === "shell").label;
            compare(label(), "Run commands and open a terminal");
            leaveOut(["terminal", "plugins"]);
            compare(label(), "Run commands");
            // The other tools of the group need no protection.
            leaveOut(["shell", "terminal"]);
            compare(label(), "See and stop running programs, check the network and open files in the editor");
            leaveOut(["terminal", "plugins"]);
            tryVerify(() => !findChild(behaviour, "terminalChoice").visible);
            tryVerify(() => !findChild(behaviour, "loadPlugins").visible);
            verify(findChild(behaviour, "commandTimePresets").visible);
            findChild(server, "serverName").text = "notes";
            findChild(server, "serverCommand").text = "npx some-server";
            verify(findChild(server, "serverConnect").enabled);
        }
    }
}
