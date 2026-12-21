// SPDX-License-Identifier: MIT
// SetupOverview.qml, Settings' Setup page: setting things up happens only in the setup wizard, so the page
// lists the wizard's steps with whether each is set up (from the saved settings) and opens the wizard on the
// step chosen ("setup:<step>" through POST /app/show). The daemon is a fake `page`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 640
    height: 900
    function i18n(text) { return text }

    QtObject {
        id: store
        property var asked: []
        property var settings: ({ui: {}, models: {lab: {}}, voice: {speech_engine: "piper", piper_model: "/v.onnx"},
                                 roles: {web_search: {server: "web", tool: "search"}}, library: {folders: [], books: []}})
        property var client: ({request: function(method, path, body, ok, fail) { store.asked = store.asked.concat([body]); ok({}); }})
        function report() {}
    }

    HappyBot.SetupOverview { id: overview; width: parent.width; page: store }

    TestCase {
        name: "SetupOverview"
        when: windowShown

        function step(id) {
            return findChild(overview, "openSetupStep-" + id);
        }

        function test_setup_icons_render_in_both_themes() {
            const original = store.settings;
            try {
                for (const mascot of [true, false]) {
                    store.settings = Object.assign({}, original, {ui: {robot_mascot: mascot, robot_style: "orbit"}});
                    for (const id of ["chat", "voice", "speech", "files", "web", "library", "photos", "pictures"]) {
                        const icon = findChild(overview, "setupStepIcon-" + id);
                        tryVerify(() => icon.valid, 5000, id);
                    }
                }
            } finally {
                store.settings = original;
            }
        }

        function test_each_step_says_if_it_is_set_up_and_opens_the_wizard_there() {
            compare(step("chat").text, "Change…");
            compare(step("speech").text, "Change…");
            compare(step("web").text, "Change…");
            compare(step("voice").text, "Set up…");
            compare(step("files").text, "Set up…");
            compare(step("library").text, "Set up…");
            mouseClick(step("library"));
            compare(store.asked[store.asked.length - 1].action, "setup:library");
            mouseClick(findChild(overview, "openSetupWizard"));
            compare(store.asked[store.asked.length - 1].action, "setup");
        }
    }
}
