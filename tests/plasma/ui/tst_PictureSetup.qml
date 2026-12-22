// SPDX-License-Identifier: MIT
// PictureSetup.qml, the wizard's Image generation step: off, it offers three ways (the local one only when this
// computer can run it); an online service is tested before it can be used and saved with its monthly limit;
// "Set it up for me" sends the model picked and follows the setup to the end; once on, family-safe can be
// switched off and the service turned off. An answer read before a change and arriving after it does not bring
// the old state back. The daemon is a fake `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 1400
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: store
        property var settings: ({ui: {}, pictures: {enabled: false}})
        property var sent: []
        property var late: null  // a list keeps the answers to GET /pictures back until `answerLate`
        function answerLate() { const answers = late; late = null; for (const answer of answers) answer(); }
        property bool on: false
        property bool localOk: true
        property bool installed: false
        property string service: "openai"
        property string quality: "standard"
        property bool avoidText: true
        property string setupState: "idle"
        property int reloads: 0
        function view() {
            return {enabled: store.on, service: store.service, quality: store.quality, avoid_text: store.avoidText,
                    detailed_prompts: true, recommended: {quality: "standard", avoid_text: true, detailed_prompts: true}, url: "https://api.openai.com", own_server: false, family_safe: true,
                    has_key: store.on, monthly_cap: 5, spent: 0.12,
                    local: {ok: store.localOk, installed: store.installed, problem: store.localOk ? "" : "Your graphics driver does not offer Vulkan.", gpu_gib: 24,
                            size: "large", warning: "", suggestion: store.on ? "z-image-turbo" : "",
                            models: [{id: "flux2-klein-4b", title: "FLUX.2 [klein] 4B", about: "Makes and changes pictures.", download_gb: 8.9,
                                      downloaded: false, fits: true, recommended: true, licence: {name: "Apache 2.0", free: true, terms: "Any use."}},
                                     {id: "z-image-turbo", title: "Z-Image-Turbo", about: "Fast.", download_gb: 9.4, downloaded: false, fits: true,
                                      recommended: false, licence: {name: "Apache 2.0", free: true, terms: "Any use."}},
                                     {id: "qwen-image", title: "Qwen-Image", about: "Best.", download_gb: 20, downloaded: false, fits: false,
                                      recommended: false, licence: {name: "Qwen research licence", free: false, terms: "Research use only."}}]},
                    setup: {state: "idle", message: ""},
                    services: {openai: {url: "https://api.openai.com", model: "gpt-image-2"}, google: {url: "https://generativelanguage.googleapis.com", model: "gemini-nano-banana-2.1"}}};
        }
        property var client: ({request: function(method, path, body, ok, fail) {
            store.sent = store.sent.concat([{method, path, body}]);
            if (method === "GET" && path === "/pictures") {
                const read = store.view();
                if (store.late) store.late.push(() => ok(read)); else ok(read);
            }
            else if (path === "/pictures/check") ok({ok: true, detail: "1 model(s) offered"});
            else if (method === "POST" && path === "/pictures") {
                if (body.quality) store.quality = body.quality;
                if (body.avoid_text !== undefined) store.avoidText = body.avoid_text;
                if (body.enabled === false) store.on = false;
                else if (body.service || body.enabled === true) store.on = true;
                ok(store.view());
            }
            else if (method === "POST" && path === "/pictures/local") { store.setupState = "working"; ok({state: "working", message: "Downloading"}); }
            else if (method === "GET" && path === "/pictures/local") ok({state: store.setupState, message: "ready"});
            else if (path === "/pictures/local/remove") { store.on = false; store.installed = false; ok(store.view()); }
            else fail({error: "not faked"});
        }})
        property string message: ""
        function reload() { reloads += 1 }
        function report(text, isError) { message = text }
    }

    HappyBot.PictureSetup { id: step; width: parent.width; page: store }
    SignalSpy { id: configured; target: step; signalName: "configured" }
    SignalSpy { id: turnedOff; target: step; signalName: "turnedOff" }

    TestCase {
        name: "PictureSetup"
        when: windowShown

        function test_an_online_service_is_tested_then_used_with_its_limit_and_can_be_turned_off() {
            store.on = false;
            step.load();
            tryVerify(() => findChild(step, "pictureOnline").visible);
            mouseClick(findChild(step, "pictureOnline"));
            verify(findChild(step, "serviceForm").visible);
            compare(findChild(step, "pictureModel").text, "gpt-image-2");  // the service's default
            const use = findChild(step, "pictureUse");
            verify(!use.enabled);  // not before a test passes
            findChild(step, "pictureKey").text = "sk-test";
            findChild(step, "pictureCap").text = "5";
            mouseClick(findChild(step, "pictureCheck"));
            const checked = store.sent[store.sent.length - 1];
            compare([checked.path, checked.body.service, checked.body.api_key, checked.body.own_server],
                    ["/pictures/check", "openai", "sk-test", false]);
            verify(use.enabled);
            mouseClick(use);
            const saved = store.sent[store.sent.length - 1].body;
            compare([saved.monthly_cap, saved.family_safe, saved.url], [5, true, "https://api.openai.com"]);
            compare(configured.count, 1);
            verify(findChild(step, "picturesOn").visible);
            const familySafe = findChild(step, "familySafeOn");
            mouseClick(familySafe);
            compare(store.sent[store.sent.length - 1].body, {family_safe: false});
            mouseClick(findChild(step, "turnOffPictures"));
            compare(store.sent[store.sent.length - 1].body, {enabled: false});
            compare(turnedOff.count, 1);
        }

        function test_a_late_answer_does_not_undo_a_change() {
            store.on = true;
            step.mode = "";
            step.load();
            compare(step.info.enabled, true);
            store.late = [];
            step.load();  // reads "on"
            step.turnOff();
            compare(step.info.enabled, false);
            store.answerLate();
            compare(step.info.enabled, false);
            turnedOff.clear();
        }

        function test_set_it_up_for_me_sends_the_model_picked_and_follows_the_setup() {
            store.on = false;
            store.localOk = true;
            step.load();
            configured.clear();
            tryVerify(() => findChild(step, "pictureLocal").enabled);
            mouseClick(findChild(step, "pictureLocal"));
            verify(findChild(step, "localForm").visible);
            compare(step.pickedModel, "flux2-klein-4b");  // the list's suggestion until the user picks
            const restricted = findChild(step, "localModel-qwen-image");
            verify(!restricted.enabled);  // does not fit this computer
            verify(restricted.text.indexOf("Research use only.") >= 0);  // its licence says what it allows
            verify(findChild(step, "localModel-flux2-klein-4b").text.indexOf("Free for any use") >= 0);
            mouseClick(findChild(step, "localModel-z-image-turbo"));
            mouseClick(findChild(step, "startPictureSetup"));
            compare(store.sent[store.sent.length - 1].body, {model: "z-image-turbo"});
            verify(step.working);
            store.setupState = "done";
            tryCompare(configured, "count", 1, 5000);
        }

        function test_a_better_model_is_suggested_when_one_is_available() {
            store.on = true;
            store.installed = true;
            step.mode = "";
            step.job = {state: "idle", message: ""};
            step.load();
            store.service = "local";
            step.load();
            tryVerify(() => findChild(step, "betterModel").visible);
            store.service = "openai";
            store.installed = false;
        }

        function test_picture_settings_change_one_at_a_time_and_go_back_to_recommended() {
            store.on = true;
            step.mode = "";
            step.job = {state: "idle", message: ""};
            step.load();
            tryVerify(() => findChild(step, "pictureSettings").visible);
            // wait for the form's layout pass, so each control is in its own row before clicking
            tryVerify(() => findChild(step, "avoidText").mapToItem(step, 0, 0).y > findChild(step, "pictureQuality").mapToItem(step, 0, 0).y);
            const recommended = findChild(step, "pictureRecommended");
            verify(!recommended.enabled);  // already at the recommended values
            const quality = findChild(step, "pictureQuality");
            quality.activated(1);
            tryVerify(() => findChild(step, "avoidText").mapToItem(step, 0, 0).y > quality.mapToItem(step, 0, 0).y);
            compare(store.sent[store.sent.length - 1].body, {quality: "higher"});
            mouseClick(findChild(step, "avoidText"));
            compare(store.sent[store.sent.length - 1].body, {avoid_text: false});
            tryVerify(() => recommended.enabled);
            mouseClick(recommended);
            compare(store.sent[store.sent.length - 1].body, {quality: "standard", avoid_text: true, detailed_prompts: true});
            tryVerify(() => !recommended.enabled);
            compare(quality.currentIndex, 0);
            findChild(step, "pictureLimit").text = "7";
            mouseClick(findChild(step, "pictureLimitSave"));
            compare(store.sent[store.sent.length - 1].body, {monthly_cap: 7});
        }

        function test_removing_the_generator_asks_once_first() {
            store.on = true;
            store.installed = true;
            step.mode = "";
            step.job = {state: "idle", message: ""};
            step.load();
            tryVerify(() => findChild(step, "removeGenerator").visible);
            mouseClick(findChild(step, "removeGenerator"));
            const yes = findChild(step, "removeGeneratorYes");
            verify(yes.visible);
            const before = store.sent.length;
            mouseClick(yes);
            compare(store.sent[before].body, {delete_downloads: true});
            verify(!findChild(step, "removeGenerator").visible);
        }

        function test_a_computer_that_cannot_run_it_says_why() {
            store.on = false;
            store.localOk = false;
            step.mode = "";
            step.job = {state: "idle", message: ""};
            step.load();
            tryVerify(() => findChild(step, "pictureLocal").visible && !findChild(step, "pictureLocal").enabled);
            verify(findChild(step, "pictureLocal").hint.indexOf("Vulkan") >= 0);
            store.localOk = true;
        }
    }
}
