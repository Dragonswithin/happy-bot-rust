// SPDX-License-Identifier: MIT
// ModelDetails.qml, one AI's own settings: what shows depends on the kind of AI (on Happy Bot's engine the
// address, model and context window are not editable; prices and a monthly limit only for an online AI; the
// API key for an online AI or the user's own server), "Saved." or the refusal shows beside the settings, and
// the thinking levels are asked again when the model id changes. The settings store is a fake `page`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 1400
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: store
        property bool refuse: false
        property int thinkingAsked: 0
        property var settings: ({models: {
            engine: {base_url: "http://127.0.0.1:43210/v1", model: "qwen", api_key: "", headers: {}, context_window: 65536, vision: false,
                     thinking: "", max_reply_tokens: 0, hand_over_long: false, input_price: 0, output_price: 0, monthly_cap: 0},
            online: {base_url: "https://api.example.com/v1", model: "big", api_key: null, headers: {}, context_window: 200000, vision: true,
                     thinking: "", max_reply_tokens: 0, hand_over_long: false, input_price: 3, output_price: 15, monthly_cap: 10},
            home: {base_url: "http://192.168.1.5:8000/v1", model: "lab", api_key: "", headers: {}, context_window: 32768, vision: false,
                   thinking: "", max_reply_tokens: 0, hand_over_long: false, input_price: 0, output_price: 0, monthly_cap: 0, own_server: true}}})
        property var client: ({request: function(method, path, body, ok) {
            if (path.startsWith("/models/thinking")) { store.thinkingAsked += 1; ok({levels: ["off", "low"], default: "", known: true}); }
        }})
        function save(change, then, failed) {
            if (store.refuse) { settings = JSON.parse(JSON.stringify(settings)); failed("That address is not allowed."); return; }
            const copy = JSON.parse(JSON.stringify(settings));
            change(copy);
            settings = copy;
            then();
        }
    }

    Column {
        width: parent.width
        HappyBot.ModelDetails { id: engine; width: parent.width; page: store; name: "engine"; engine: true }
        HappyBot.ModelDetails { id: online; width: parent.width; page: store; name: "online"; online: true }
        HappyBot.ModelDetails { id: home; width: parent.width; page: store; name: "home"; ownServer: true }
    }

    TestCase {
        name: "ModelDetails"
        when: windowShown

        function test_each_kind_of_ai_shows_what_applies_to_it() {
            verify(findChild(engine, "modelAddress").readOnly && findChild(engine, "modelId").readOnly);
            verify(findChild(engine, "engineContextWindow").visible && !findChild(engine, "modelContextWindow").visible);
            verify(findChild(engine, "engineContextWindow").text.indexOf("65,536") >= 0
                   || findChild(engine, "engineContextWindow").text.indexOf("65536") >= 0);
            verify(!findChild(engine, "modelKeyRow").visible && !findChild(engine, "modelPrices").visible
                   && !findChild(engine, "modelMonthlyLimit").visible);
            verify(!findChild(online, "modelAddress").readOnly && findChild(online, "modelContextWindow").visible);
            verify(findChild(online, "modelKeyRow").visible && findChild(online, "modelPrices").visible
                   && findChild(online, "modelMonthlyLimit").visible);
            verify(findChild(home, "modelKeyRow").visible);  // the user's own server may need a key
            verify(!findChild(home, "modelPrices").visible && !findChild(home, "modelMonthlyLimit").visible);
        }

        function test_saved_or_refused_shows_beside_the_settings() {
            const address = findChild(home, "modelAddress");
            address.text = "http://192.168.1.6:8000/v1";
            address.editingFinished();
            compare(findChild(home, "modelSettingsStatus").message, "Saved.");
            store.refuse = true;
            address.text = "http://bad";
            address.editingFinished();
            const status = findChild(home, "modelSettingsStatus");
            compare([status.message, status.type], ["That address is not allowed.", 3]);  // 3: Kirigami.MessageType.Error
            store.refuse = false;
        }

        function test_thinking_levels_are_asked_again_for_a_new_model_id() {
            const asked = store.thinkingAsked;
            const id = findChild(online, "modelId");
            id.text = "bigger";
            id.editingFinished();
            compare(store.thinkingAsked, asked + 1);
        }
    }
}
