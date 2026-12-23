// SPDX-License-Identifier: MIT
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 900
    function i18n(text, value) { return value === undefined ? text : text.replace("%1", value); }
    function i18np(one, many, n) { return n === 1 ? one : many; }

    QtObject {
        id: store
        property var settings: ({
            auto_rank_models: true, model_order: ["one", "two"], active_model: "one",
            // Whole entries, as the daemon sends them (each model's Settings shows every field).
            models: {one: {base_url: "http://localhost:80", model: "one", context_window: 32768, vision: false, hand_over_long: false},
                     two: {base_url: "https://example.test", model: "two", context_window: 0, vision: false, hand_over_long: false}}
        })
        property var rankedModels: ["two", "one"]
        property var lastUse: null
        property var starterCalls: []
        property var client: ({request: function(method, path, body, success) {
            if (path === "/models/discover") success({services: []});
            if (path === "/models/use") store.lastUse = body;
            if (path.startsWith("/models/starter")) {
                store.starterCalls.push({method, path, body});
                success({state:"working", message:"Downloading"});
            }
        }})
        function save(change) {
            const copy = JSON.parse(JSON.stringify(settings));
            change(copy);
            settings = copy;
        }
    }

    HappyBot.SetupModels {
        id: page
        width: parent.width
        page: store
    }
    Component {
        id: wizardChat  // the setup wizard's Chat step, as narrow as its card
        HappyBot.SetupModels { page: store; guided: true; width: 440 }
    }
    Component {
        id: simpleChat  // the same step before any model is set up
        HappyBot.SetupModels { page: store; guided: true; simpleSetup: true; width: 440 }
    }
    Component {
        id: advancedPage
        HappyBot.AdvancedModels { page: store; width: 700 }
    }

    Component {
        id: modelSettingsPage
        HappyBot.ConfigChatModels { width: 720; height: 900 }
    }

    TestCase {
        name: "ModelOrder"
        when: windowShown
        // In the wizard's narrower card, Test and Remove stay on the right of each model, on its first line.
        function test_wizard_rows_keep_their_buttons_on_the_right() {
            const chat = createTemporaryObject(wizardChat, parent);
            const list = findChild(chat, "wizardYourModels");
            tryVerify(() => list.visible && !!list.item);
            const actions = findChild(list.item, "modelRowActions");
            verify(actions.visible);
            const at = actions.mapToItem(list.item, 0, 0);
            const rowStart = actions.parent.mapToItem(list.item, 0, 0);
            verify(at.x > list.item.width / 2, "the buttons are on the right");
            compare(Math.round(at.y), Math.round(rowStart.y));  // beside the model, not under it
            // With ranking by hand, Move up and Move down join them there.
            store.settings = Object.assign({}, store.settings, {auto_rank_models: false});
            const manual = findChild(list.item, "modelRowActions");
            tryVerify(() => manual.children.filter(child => child.visible).length === 5);  // up, down, Settings, Test, Remove
            tryVerify(() => manual.mapToItem(list.item, 0, 0).x > list.item.width / 3);
            compare(Math.round(manual.mapToItem(list.item, 0, 0).y), Math.round(manual.parent.mapToItem(list.item, 0, 0).y));
            store.settings = Object.assign({}, store.settings, {auto_rank_models: true});
            // Each model has its own Settings, opened under its row.
            const settings = findChild(list.item, "modelSettings-one");
            verify(settings.visible);
            mouseClick(settings);
            const panel = findChild(list.item, "modelSettingsPanel-one");
            tryVerify(() => panel.visible && !!panel.item);
            // Thinking (the model's default, then the levels; the usual ones when the server lists none) and
            // the longest reply.
            const thinking = findChild(panel.item, "modelThinking");
            compare(thinking.count, 5);
            compare(thinking.currentIndex, 0);
            thinking.activated(1);
            compare(store.settings.models.one.thinking, "off");
            verify(findChild(panel.item, "modelLongestReply").visible);
            const picker = findChild(chat, "chatRouterPicker");
            picker.activated(2);
            verify(!findChild(panel.item, "routingHint-one").visible);
            picker.activated(0);
        }

        function test_settings_order_and_handoff_survive_theme_switch() {
            let saved = JSON.parse(JSON.stringify(store.settings));
            saved.ui = {robot_mascot:true, robot_style:"orbit"};
            const client = {request(method, path, body, ok) {
                if (path === "/settings") {
                    if (method === "PUT") saved = body.settings;
                    ok({settings:saved, ranked_models:["two","one"]});
                } else ok({});
            }};
            const config = createTemporaryObject(modelSettingsPage, parent, {client:client});
            verify(config);
            const backend = findChild(config, "chatModelStore");
            const automatic = findChild(config, "automaticModelOrder");
            waitForRendering(automatic);
            mouseClick(automatic);
            compare(saved.auto_rank_models, false);
            const actions = findChild(config, "modelRowActions");
            actions.children.find(item => item.text === "Ask one later").clicked();
            compare(saved.model_order, ["two", "one"]);
            const handoff = findChild(config, "modelHandoff-two");
            compare(handoff.accent, HappyBot.Look.robotDesign("orbit").accent);
            waitForRendering(handoff);
            mouseClick(handoff);
            verify(saved.models.two.hand_over_long);
            verify(findChild(config, "handoffRoute-two").text.includes("one is next in line"));
            verify(findChild(config, "handoffRoute-one").text.includes("Last available model"));
            findChild(config, "modelSettings-two").checked = true;
            verify(findChild(config, "modelSettingsPanel-two").item);
            backend.save(settings => { settings.ui.robot_mascot = false; });
            compare(handoff.nativeLook, true);
            waitForRendering(handoff);
            mouseClick(handoff);
            compare(saved.models.two.hand_over_long, false);
            const router = findChild(config, "chatRouterPicker");
            compare(router.nativeLook, true);
            verify(!router.visible);
            waitForRendering(automatic);
            mouseClick(automatic);
            verify(router.visible);
            router.activated(1);
            verify(saved.models.one.chat_router);
            verify(!handoff.visible);
            const detailButton = findChild(config, "modelSettings-two");
            detailButton.checked = false;
            verify(!findChild(config, "routingHint-two"));
            detailButton.checked = true;
            const hint = findChild(config, "routingHint-two");
            verify(hint.visible);
            hint.text = "Comparing long documents";
            hint.editingFinished();
            compare(saved.models.two.routing_hint, hint.text);
            backend.save(settings => { settings.ui.robot_mascot = true; });
            compare(router.nativeLook, false);
            waitForRendering(automatic);
            mouseClick(automatic);
            verify(handoff.visible && !router.visible);
            verify(saved.models.one.chat_router);
            waitForRendering(automatic);
            mouseClick(automatic);
            compare(router.currentIndex, 1);
            verify(router.visible && !handoff.visible);
            router.activated(0);
            verify(handoff.visible);
        }

        function test_a_model_server_can_be_used_where_no_download_fits_data() {
            return [{tag:"mascot", mascot:true}, {tag:"native", mascot:false}];
        }
        function test_a_model_server_can_be_used_where_no_download_fits(theme) {
            const original = store.settings;
            try {
                store.settings = Object.assign({}, original, {models:{}, model_order:[], active_model:"", ui:{robot_mascot:theme.mascot, robot_style:"orbit"}});
                const chat = createTemporaryObject(simpleChat, parent);
                const running = findChild(chat, "simpleRunningModel");
                const server = findChild(chat, "simpleOwnServer");
                const fits = {model:"one", download_gb:2};
                chat.options = {chat:fits, fitting_models:[fits], ollama_supported:true};
                verify(!running.visible && !server.visible);
                chat.options = {fitting_models:[], ollama_supported:false};
                verify(running.visible && server.visible);
                compare(running.nativeLook, !theme.mascot);
                verify(!findChild(chat, "chatDownloadLocation").visible);  // nothing can be downloaded
                running.forceActiveFocus();
                keyClick(Qt.Key_Space);
                compare(chat.adding, "local");
                tryVerify(() => findChild(chat, "rescanModels").visible);
                verify(!running.visible);
                verify(chat.goBack());
                verify(server.visible);
                server.clicked();
                verify(findChild(chat, "ownServerLoader").item.visible);
                verify(chat.goBack() && !chat.goBack());
            } finally {
                store.settings = original;
            }
        }

        function test_recommend_a_router_for_this_computer() {
            const original = store.settings;
            try {
                const compact = {model:"one", download_gb:2, use_gpu:true, memory_gib:6};
                page.guided = true;
                page.options = {quick:compact, chat:compact, fitting_models:[compact]};
                const download = findChild(page, "downloadRecommendedRouter");
                verify(download.visible);
                compare(download.text, "Download recommended router");
                verify(download.hint.includes("hasn’t been downloaded"));
                page.options = {quick:Object.assign({}, compact, {downloaded:true}), chat:compact, fitting_models:[compact]};
                compare(download.text, "Use downloaded router");
                download.clicked();
                compare(store.starterCalls[0].body, {model:"one", router:true});
                page.adding = "";
                page.starterJob = {state:"idle"};
                store.save(settings => {
                    settings.models.one.routing_profile = {tools:"verified", reply_ms:350};
                    settings.models.two.routing_profile = {tools:"verified", reply_ms:100};
                });
                verify(!download.visible);
                compare(page.recommendedRouter, "one"); // the quicker hosted service is ineligible
                store.save(settings => { settings.models.two.base_url = "http://localhost:81"; });
                compare(page.recommendedRouter, "one"); // only one is a compact model that fits
                page.options = {quick:compact, chat:compact, fitting_models:[compact, {model:"two", download_gb:3}]};
                compare(page.recommendedRouter, "two"); // comparable models use the measured timings
                page.options = {quick:compact, chat:compact, fitting_models:[compact]};
                const picker = findChild(page, "chatRouterPicker");
                verify(picker.model[1].includes("recommended"));
                const automatic = findChild(page, "automaticModelOrder");
                automatic.checked = false;
                automatic.toggled();
                automatic.checked = true;
                automatic.toggled();
                compare(page.routerName, "one");
            } finally {
                page.routerSetupModel = "";
                page.selectedModel = "";
                page.options = null;
                page.guided = false;
                page.adding = "";
                store.starterCalls = [];
                store.settings = original;
            }
        }

        function test_starter_setup_submits_only_the_chosen_model() {
            try {
                page.options = {chat:{model:"demo:small", download_gb:1, memory_gib:2}};
                const install = findChild(page, "installLocalStarter");
                verify(install.enabled);
                install.clicked();
                compare(store.starterCalls[0], {method:"POST", path:"/models/starter", body:{model:"demo:small"}});
                verify(!install.enabled);
                verify(page.installingStarter);
            } finally {
                page.starterJob = {state:"idle"};
                page.options = null;
                store.starterCalls = [];
            }
        }
        function test_picture_suggestion_keeps_a_text_model_as_the_default() {
            const pictures = findChild(page, "preferScreenshotModel");
            try {
                page.options = {chat:{model:"text", vision:false}, picture:{model:"image", vision:true}};
                compare(page.starterChat.model, "text");
                pictures.checked = true;
                compare(page.starterChat.model, "image");
                findChild(page, "installLocalStarter").clicked();
                compare(store.starterCalls[0].body, {model:"image"});
            } finally {
                pictures.checked = false;
                page.starterJob = {state:"idle"};
                page.options = null;
                store.starterCalls = [];
            }
        }
        function test_select_another_fitting_model() {
            try {
                const models = [{model:"first", download_gb:3, vision:true}, {model:"second", download_gb:1, vision:false}];
                page.guided = true;
                page.adding = "download";
                page.options = {chat:models[0], quick:models[1], fitting_models:models};
                const quick = findChild(page, "starterSpeedChoice");
                const original = store.settings;
                try {
                    for (const mascot of [true, false]) {
                        store.save(settings => { settings.ui = {robot_mascot:mascot, robot_style:"orbit"}; });
                        compare(quick.nativeLook, !mascot);
                        quick.clicked();
                    }
                } finally { store.settings = original; }
                const picker = findChild(page, "fittingModelPicker");
                const choices = findChild(page, "otherStarterChoices");
                compare(page.starterChat.model, "first");
                verify(!picker.visible);
                choices.checked = true;
                verify(picker.visible);
                // Each choice says whether it can be given pictures; the line under it says what it can do.
                verify(picker.model[0].endsWith("· Reads pictures") && picker.model[1].endsWith("· Text only"));
                const can = findChild(page, "starterCapabilities");
                verify(can.visible && can.text.includes("read pictures you give it"));
                verify(findChild(page, "starterCapabilityNote").text.includes("none of them make pictures or listen to audio"));
                picker.activated(1);
                compare(page.starterChat.model, "second");
                verify(can.text.includes("It can't read pictures"));
                findChild(page, "installLocalStarter").clicked();
                compare(store.starterCalls[0].body, {model:"second"});
                page.options = {chat:models[0], fitting_models:[models[0]]};
                compare(page.starterChat.model, "first");
            } finally {
                findChild(page, "otherStarterChoices").checked = false;
                page.starterJob = {state:"idle"};
                page.guided = false;
                page.adding = "";
                page.options = null;
                store.starterCalls = [];
            }
        }
        function test_connect_by_address_after_search() {
            const original = store.settings;
            page.guided = true;
            try {
                const findModels = findChild(page, "setupChatExisting");
                compare(findModels.text, "Find a running local model");
                findModels.clicked();
                verify(page.scanned && !page.scanning);
                const manual = findChild(page, "connectModelByAddress");
                const rescan = findChild(page, "rescanModels");
                for (const mascot of [true, false]) {
                    store.save(settings => { settings.ui = {robot_mascot: mascot}; });
                    for (const button of [rescan, manual]) {
                        compare(button.background === button.mascotSurface, mascot);
                        compare(button.accent, page.accent);
                    }
                }
                verify(manual.visible);
                manual.toggle();
                const submit = findChild(page, "submitModelConnection");
                verify(!submit.enabled);
                findChild(page, "modelServerAddress").text = "http://[::1]:8080/api";
                findChild(page, "modelServerId").text = "example";
                const key = findChild(page, "modelServerKey");
                key.text = "test-key";
                verify(submit.enabled);
                submit.clicked();
                compare(store.lastUse, {base_url:"http://[::1]:8080/api", model:"example", api_key:"test-key", job:"none"});
                compare(key.text, "");
                verify(page.setupBusy);
                page.usingKey = "";
                verify(page.goBack());
                verify(!manual.checked);
                verify(findChild(page, "rescanModels").visible);
                page.found = [{base_url:"http://localhost:8080/v1", port:8080, models:[{id:"example", loaded:true}]}];
                verify(manual.visible);
            } finally {
                page.usingKey = "";
                page.adding = "";
                page.guided = false;
                page.scanned = false;
                page.found = [];
                store.settings = original;
            }
        }
        function test_connection_form_theme_data() {
            return [{tag:"Wizard", advanced:false}, {tag:"Advanced settings", advanced:true}];
        }
        function test_connection_form_theme(entry) {
            const original = store.settings;
            page.guided = true;
            try {
                store.save(settings => {
                    settings.auto_rank_models = false;
                    settings.ui = {robot_mascot:true, robot_style:"orbit"};
                });
                const host = entry.advanced ? createTemporaryObject(advancedPage, page.parent) : page;
                if (entry.advanced) {
                    findChild(host, "addCustomModel").click();
                } else {
                    findChild(page, "setupChatExisting").clicked();
                    findChild(page, "connectModelByAddress").click();
                }
                const address = findChild(host, "modelServerAddress");
                const model = findChild(host, "modelServerId");
                const key = findChild(host, "modelServerKey");
                const checkbox = findChild(host, "defaultModelCheckBox");
                const submit = findChild(host, "submitModelConnection");
                verify(!submit.enabled && checkbox.visible);
                address.text = "http://localhost:8080/v1";
                model.text = "demo";
                key.text = "test-key";
                for (const mascot of [true, false, true]) {
                    store.save(settings => { settings.ui.robot_mascot = mascot; });
                    for (const field of [address, model, key]) {
                        const surface = field.children.find(child => child instanceof HappyBot.SetupFieldSurface);
                        compare(surface.visible, mascot);
                        compare(field.background.opacity, mascot ? 0 : 1);
                        if (mascot) {
                            compare(surface.accent, HappyBot.Look.robotDesign("orbit").accent);
                            compare(field.selectionColor, surface.accent);
                            field.forceActiveFocus();
                            tryVerify(() => surface.emphasized);
                        }
                    }
                    verify(submit.enabled && submit.background.visible && submit.contentItem.visible);
                    compare(submit.background === submit.mascotSurface, mascot);
                    compare(checkbox.indicator.opacity, mascot ? 0 : 1);
                    compare(key.echoMode, TextInput.Password);
                    key.rightActions[0].trigger();
                    compare(key.displayText, "test-key");
                    key.rightActions[0].trigger();
                }
                checkbox.click();
                verify(!checkbox.checked);
                submit.click();
                compare(store.lastUse, {base_url:address.text, model:"demo", api_key:"test-key", job:"none"});
                compare(key.text, "");
            } finally {
                page.usingKey = "";
                page.guided = false;
                page.adding = "";
                page.scanned = false;
                store.settings = original;
            }
        }
        function test_default_button_tracks_saved_choice() {
            const original = store.settings;
            try {
                store.save(settings => { settings.auto_rank_models = false; });
                page.adding = "local";
                page.found = [{base_url: "http://localhost:80/v1", port: 80,
                               models: [{id:"example", loaded:true, configured_as:null}]}];
                const button = findChild(page, "defaultModelButton");
                verify(button);
                compare(button.text, "Add as default");
                button.clicked();
                compare(store.lastUse.job, "main");
                compare(store.lastUse.model, "example");
                page.usingKey = "";
                store.save(settings => {
                    settings.models.two = {base_url: "http://localhost:80/", model: "example"};
                });
                compare(button.text, "Make default");
                store.save(settings => { settings.active_model = "two"; });
                compare(button.text, "Default model");
                verify(!button.enabled);
            } finally {
                store.settings = original;
                page.adding = "";
                page.found = [];
                page.usingKey = "";
            }
        }
        function test_discovered_service_precedes_starter_download() {
            try {
                page.options = {chat:{model:"starter", download_gb:5}, gpu_name:"Graphics", gpu_shared:true};
                const heading = findChild(page, "localModelSuggestion");
                verify(heading.text.includes("starter"));
                page.adding = "local";
                page.found = [{base_url:"http://localhost:80/v1", port:80, models:[{id:"existing", loaded:true}]}];
                verify(heading.text.includes("existing"));
                page.found = [];
                verify(heading.text.includes("starter"));
            } finally {
                page.options = null;
                page.adding = "";
                page.found = [];
            }
        }
        function test_manual_order_survives_switching() {
            compare(page.order, ["two", "one"]);
            const toggle = findChild(page, "automaticModelOrder");
            verify(toggle);
            mouseClick(toggle);
            compare(store.settings.auto_rank_models, false);
            compare(page.order, ["one", "two"]);
            mouseClick(toggle);
            compare(page.order, ["two", "one"]);
        }
    }
}
