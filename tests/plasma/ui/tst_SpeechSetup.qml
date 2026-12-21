// SPDX-License-Identifier: MIT
// SetupVoice.qml, the wizard's voice typing step: in its custom form, a speech service's API key can be shown while typed and is
// saved by its "Save key" button, not only by leaving the field (an on-screen keyboard closing does not always
// do that; roadmap Phase 27); a failed discovery opens the recovery options, where a local Whisper model file is
// checked before it is used. The settings store is a fake that keeps what is saved; nothing is sent.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 680
    height: 1100
    function i18n(text) { return text }

    QtObject {
        id: store
        property var settings: ({voice: {base_url: "http://localhost:1234/v1", language: "de", enabled: true}, agent: {}, ui: {}})
        property bool passes: false
        property var client: ({request: function(method, path, body, ok, fail) {
            if (path === "/voice/check" && store.passes) ok({ok:true});
            else fail({code:"not_found", error:"Service unavailable"});
        }})
        function save(change, done) {
            const copy = JSON.parse(JSON.stringify(settings));
            change(copy);
            settings = copy;
            if (done) done();
        }
    }
    HappyBot.SetupVoice {
        id: voice
        width: parent.width
        page: store
        options: ({speech_model:"base", package_hint:"fedora", whisper_cli:false})
    }
    TestCase {
        name: "SpeechSetup"
        when: windowShown
        function test_an_api_key_is_saved_by_its_button() {
            voice.advanced = true;  // "Custom speech input", where a service's key is typed
            const key = findChild(voice, "voiceApiKey");
            const save = findChild(voice, "voiceApiKeySave");
            tryVerify(() => key.visible);
            verify(!save.enabled);
            key.text = "sk-test";
            verify(save.enabled);
            mouseClick(save);
            compare(store.settings.voice.api_key, "sk-test");
            compare(key.text, "");
            voice.advanced = false;
        }

        function test_failed_discovery_opens_working_recovery() {
            const options = findChild(voice, "speechSetupHelp")
            verify(!options.checked)
            voice.find()
            verify(options.checked)
            verify(findChild(voice, "chooseSpeechModel").visible)
            voice.useLocalFile("/tmp/example.bin")
            compare(store.settings.voice.input_engine, undefined)
            store.passes = true
            voice.useLocalFile("/tmp/example.bin")
            compare(store.settings.voice.input_engine, "whisper_cli")
            compare(store.settings.voice.whisper_model, "/tmp/example.bin")
            compare(store.settings.voice.language, "de")
            verify(store.settings.voice.enabled)
        }
    }
}
