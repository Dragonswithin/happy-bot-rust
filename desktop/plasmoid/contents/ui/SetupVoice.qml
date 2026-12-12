/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import QtQuick.Dialogs as Dialogs

import org.kde.kirigami as Kirigami

/**
 * The setup wizard's Voice typing step (FirstRunSetup.qml): talking to
 * Happy Bot instead of typing. Its fields map one to one onto the daemon's
 * `voice` settings (src/happy_bot/voice.py): whether the microphone shows
 * (`enabled`; in the panel's search bar, the popup and the floating Happy
 * Bot), the speech-to-text service's address (`base_url`, any server with an
 * OpenAI-style `/audio/transcriptions`), the model name sent with the sound
 * (`model`, optional) and the language spoken (`language`).
 *
 * "Find on this computer" asks the daemon to try the model services on this
 * computer (`POST /voice/find`) and fills in the first that turns speech into
 * text; "Test" sends half a second of silence to the address as typed
 * (`POST /voice/check`). Each field is saved when it is left, through
 * `page.save` (DaemonSettings.qml), which also shows the daemon's message.
 * The "Talk to Happy Bot" shortcut has no key until the user gives it one in
 * System Settings (desktop/happy-bot-shortcuts.desktop). Once voice typing is
 * on, hands-free ("Hey Happy Bot") is switched here too (HandsFreeSetup.qml).
 * The section keeps only `busy`, while a Find or Test is running.
 */
SettingsSection {
    id: section
    property string route: ""
    readonly property bool setupBusy: busy
    signal configured()
    function goBack() {
        if (!route) return false;
        route = "";
        result = "";
        return true;
    }
    property bool advanced: false
    title: advanced ? Messages.i18n("Custom speech input") : Messages.i18n("Voice input")
    iconName: "audio-input-microphone"
    description: advanced ? Messages.i18n("Configure an existing transcription service or a custom speech model.") : Messages.i18n("Press the microphone and speak. Pausing, or pressing it again, sends your words to the AI.")

    appearance: page.settings?.ui
    property var options: null
    signal refreshRequested()
    property bool guidedPick: false
    required property var page
    readonly property var voice: page.settings && page.settings.voice ? page.settings.voice : null
    readonly property string engine: voice?.input_engine || "service"
    property bool busy: false
    property string result: ""
    property bool resultIsError: false

    function showResult(text, isError) {
        section.result = text;
        section.resultIsError = isError;
    }

    function set(key, value) {
        if (section.voice && section.voice[key] !== value) {
            section.page.save(function(settings) { settings.voice[key] = value; });
        }
    }

    function typed() {
        return { input_engine: section.engine, whisper_model: section.voice?.whisper_model || "",
                 api_key: section.voice?.api_key === null ? null : section.voice?.api_key || "", enabled: micShown.checked, base_url: address.text.trim(), model: model.text.trim(),
                 language: language.text.trim() };
    }

    function find() {
        section.busy = true;
        section.showResult(Messages.i18n("Looking for a speech-to-text service on this computer…"), false);
        section.page.client.request("POST", "/voice/find", {}, function(data) {
            section.busy = false;
            section.page.save(function(settings) {
                settings.voice.input_engine = "service";
                settings.voice.base_url = data.base_url;
                settings.voice.api_key = "";
                settings.voice.model = "";
                settings.voice.enabled = true;
            }, () => { section.showResult(Messages.i18n("Voice typing is ready."), false); section.configured(); });
        }, function(data) {
            section.busy = false;
            section.showRecovery(data, true);
        });
    }

    function test() {
        section.showResult(Messages.i18n("Testing the speech service…"), false);
        section.busy = true;
        section.page.client.request("POST", "/voice/check", { voice: section.typed() }, function(data) {
            section.busy = false;
            section.showResult(section.voice?.enabled ? Messages.i18n("The speech service answers. Press the microphone and talk.")
                : Messages.i18n("The speech service answers. Turn on Show the microphone to start dictating."), false);
        }, function(data) {
            section.busy = false;
            section.showRecovery(data, false);
        });
    }

    function showRecovery(data, finding) {
        help.checked = true;
        if (section.advanced) { section.showResult(data.error || Messages.i18n("Could not test speech input."), true); return; }
        if (!section.embedded) Qt.callLater(() => help.forceActiveFocus());
        section.refreshRequested();
        section.showResult(finding && data.code === "not_found"
            ? Messages.i18n("No running speech service was found. Set up on-device dictation below or connect a transcription service.")
            : data.error || Messages.i18n("Speech input is unavailable. Choose a setup option below."), true);
    }

    function useLocalFile(path) {
        const language = section.voice?.language || "";
        const candidate = {input_engine: "whisper_cli", whisper_model: path, language: language};
        section.busy = true;
        section.showResult(Messages.i18n("Testing the speech model on this computer…"), false);
        section.page.client.request("POST", "/voice/check", {voice: candidate}, function() {
            section.busy = false;
            section.page.save(function(settings) {
                settings.voice.input_engine = "whisper_cli";
                settings.voice.whisper_model = path;
                settings.voice.enabled = true;
            }, function() {
                section.showResult(Messages.i18n("Voice typing is ready. Press the microphone and speak."), false);
                section.configured();
            });
        }, function(data) {
            section.busy = false;
            section.showRecovery(data, false);
        });
    }

    ColumnLayout {
        visible: section.embedded && !section.route
        Layout.fillWidth: true
        spacing: Kirigami.Units.largeSpacing
        SetupChoice {
            visible: !section.page.settings?.agent?.local_only && !!section.options
            text: Messages.i18n("Set up on-device dictation")
            hint: Messages.i18n("Download a speech model. Your audio stays here.")
            symbol: "audio-input-microphone"
            nativeLook: section.nativeLook
            accent: section.accent
            onClicked: section.route = "download"
        }
        SetupChoice {
            text: Messages.i18n("Use a speech model file")
            symbol: "document-open"
            nativeLook: section.nativeLook
            accent: section.accent
            enabled: !section.busy
            onClicked: { section.guidedPick = true; whisperPicker.open(); }
        }
        SetupChoice {
            text: Messages.i18n("Find an installed speech service")
            symbol: "edit-find"
            nativeLook: section.nativeLook
            accent: section.accent
            enabled: !section.busy
            onClicked: { section.route = "find"; section.find(); }
        }
    }
    Kirigami.InlineMessage {
        Layout.fillWidth: true
        visible: section.result.length > 0
        type: section.resultIsError ? Kirigami.MessageType.Warning : Kirigami.MessageType.Information
        text: section.result
    }
    SetupCheckBox {
        id: help
        objectName: "speechSetupHelp"
        visible: !section.advanced && !section.embedded
        text: Messages.i18n("Show voice setup options")
        checked: section.voice !== null && section.engine === "service" && !section.voice.base_url
    }
    VoiceSetupGuide {
        accent: section.accent
        nativeLook: section.nativeLook
        Layout.fillWidth: true
        compact: section.embedded
        visible: !section.advanced && (section.embedded ? section.route === "download" : help.checked)
        options: section.options
        busy: section.busy
        localOnly: section.page.settings?.agent?.local_only === true
        onChooseModel: { section.guidedPick = true; whisperPicker.open(); }
        onPrepare: size => {
            section.busy = true;
            section.showResult(Messages.i18n("Preparing the speech engine and model. The first download can take a few minutes."), false);
            section.page.client.request("POST", "/voice/prepare", {size}, function(data) {
                section.refreshRequested();
                section.useLocalFile(data.path);
            }, function(data) {
                section.busy = false;
                section.showRecovery(data, false);
            });
        }
        onFindService: section.find()
    }

    SetupCheckBox {
        id: micShown
        visible: !section.advanced && !section.embedded
        text: Messages.i18n("Show the microphone")
        checked: section.voice?.enabled ?? false
        onToggled: section.set("enabled", checked)
    }

    ThemedControls.Button {
        visible: !section.embedded && !section.advanced && !!section.voice && (section.engine !== "service" || !!section.voice.base_url)
        text: Messages.i18n("Test voice input")
        enabled: !section.busy
        onClicked: section.test()
    }

    HandsFreeSetup {
        objectName: "handsFreeSetup"
        visible: !section.advanced && !!section.voice?.enabled
        page: section.page
    }

    Kirigami.FormLayout {
        visible: section.advanced
        Layout.fillWidth: true

        AssistantComboBox {
            Accessible.name: Messages.i18n("Speech input")
            Kirigami.FormData.label: Messages.i18n("Speech input")
            accent: section.accent
            nativeLook: section.nativeLook
            model: [Messages.i18n("Transcription service"), Messages.i18n("Local whisper.cpp"), Messages.i18n("Live Whisper over D-Bus")]
            readonly property var engines: ["service", "whisper_cli", "live_dbus"]
            currentIndex: engines.indexOf(section.engine)
            onActivated: index => section.set("input_engine", engines[index])
        }
        ThemedControls.Button {
            visible: section.engine === "whisper_cli"
            Kirigami.FormData.label: Messages.i18n("Whisper model")
            text: section.voice?.whisper_model?.split("/").pop() || Messages.i18n("Choose model file…")
            onClicked: { section.guidedPick = false; whisperPicker.open(); }
        }
        QQC2.Label {
            visible: section.engine === "live_dbus"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("Uses completed phrases from the running org.kde.assistant.stt service while Happy Bot is listening.")
        }
        QQC2.Label {
            visible: section.engine === "service"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: section.page.settings?.agent?.local_only
                ? Messages.i18n("Enter your local server’s API base URL. It must support audio/transcriptions.")
                : Messages.i18n("Enter the API base URL, speech model and key supplied by your transcription provider, then select Test speech service. For example, Groq uses https://api.groq.com/openai/v1 and whisper-large-v3-turbo.")
        }
        ThemedControls.Button {
            visible: section.engine === "service" && !section.page.settings?.agent?.local_only
            text: Messages.i18n("Groq speech setup guide…")
            onClicked: Qt.openUrlExternally("https://console.groq.com/docs/speech-to-text")
        }
        ThemedControls.TextField {
            id: address
            visible: section.engine === "service"
            Kirigami.FormData.label: Messages.i18n("Service address:")
            Layout.fillWidth: true
            placeholderText: Messages.i18n("Your transcription provider’s API base URL")
            text: section.voice?.base_url || ""
            onEditingFinished: section.set("base_url", text.trim())
        }

        ThemedControls.Button {
            visible: section.engine === "service"
            text: Messages.i18n("Find on this computer")
            icon.name: "edit-find"
            enabled: !section.busy
            onClicked: section.find()
        }

        // The key can be shown to check what was typed, and saved with a button as well as by leaving the field,
        // which an on-screen keyboard does not always do (roadmap Phase 27).
        RowLayout {
            visible: section.engine === "service"
            Kirigami.FormData.label: Messages.i18n("API key")
            ThemedControls.PasswordField {
                id: voiceKey
                objectName: "voiceApiKey"
                Layout.fillWidth: true
                placeholderText: section.voice?.api_key === null ? Messages.i18n("Saved key") : Messages.i18n("Optional")
                onEditingFinished: if (text) { section.set("api_key", text); clear() }
            }
            ThemedControls.Button {
                objectName: "voiceApiKeySave"
                text: Messages.i18n("Save key")
                enabled: voiceKey.text.length > 0
                onClicked: { section.set("api_key", voiceKey.text); voiceKey.clear(); }
            }
        }
        ThemedControls.Button {
            visible: section.engine === "service" && section.voice?.api_key === null
            text: Messages.i18n("Remove saved key")
            onClicked: section.set("api_key", "")
        }
        ThemedControls.TextField {
            id: model
            visible: section.engine === "service"
            Kirigami.FormData.label: Messages.i18n("Speech model:")
            Layout.fillWidth: true
            placeholderText: Messages.i18n("Optional, e.g. whisper-v3:turbo")
            text: section.voice?.model || ""
            onEditingFinished: section.set("model", text.trim())
        }

        ThemedControls.TextField {
            id: language
            visible: section.engine !== "live_dbus"
            Kirigami.FormData.label: Messages.i18n("Language code:")
            Layout.preferredWidth: Kirigami.Units.gridUnit * 8
            placeholderText: Messages.i18n("e.g. en or de")
            text: section.voice?.language ?? "en"
            onEditingFinished: section.set("language", text.trim())
        }

        ThemedControls.Button {
            text: Messages.i18n("Test speech service")
            icon.name: "media-playback-start"
            enabled: !section.busy && (section.engine !== "service" || address.text.trim().length > 0)
            onClicked: section.test()
        }
    }

    Dialogs.FileDialog {
        // A chooser is an ordinary window: belong to Happy Bot's own window, and let it step below
        // the chooser while open (PositionedWindow.qml). Not set by default for a dialog inside an item.
        parentWindow: section.Window.window
        onVisibleChanged: parentWindow?.chooserVisible?.(visible)
        id: whisperPicker
        title: Messages.i18n("Choose a local whisper.cpp model")
        onAccepted: {
            const path = decodeURIComponent(String(selectedFile).replace(/^file:\/\//, ""));
            if (section.guidedPick) section.useLocalFile(path);
            else section.set("whisper_model", path);
        }
    }

    QQC2.Label {
        visible: section.advanced
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        text: Messages.i18n("Set a key for “Talk to Happy Bot” in System Settings → Shortcuts → Happy Bot Shortcuts.")
    }
}
