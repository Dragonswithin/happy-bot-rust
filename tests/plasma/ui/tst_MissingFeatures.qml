// SPDX-License-Identifier: MIT
// The daemon names the features a system does not have yet (`missing` in /health; today only on
// Windows). No page may offer one of them: the wizard's steps and Settings' list of them, Home's
// buttons, the tool permissions and the notification choices leave it out. Without `missing`, as
// on Linux, everything is offered. The daemon is a stand-in that answers nothing.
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
        property var settings: ({ui: {}, approval_policy: "danger", agent: {app_context: "local", local_only: false,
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
            for (const id of ["shell", "gui", "system"]) verify(!ids(behaviour.groups).includes(id));
            verify(ids(behaviour.groups).includes("files"));
            verify(!behaviour.typingOffered);
            verify(!findChild(notifications, "mascot_nudges").visible);
            verify(!findChild(notifications, "notify_temperature").visible);
            tryVerify(() => findChild(notifications, "notifyWhenDone").visible);
        }
    }
}
