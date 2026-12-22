/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "localPaths.js" as LocalPaths

/**
 * Read aloud's settings, the setup wizard's Read aloud step
 * (FirstRunSetup.qml): how Happy Bot speaks a reply (src/happy_bot/read_aloud.py).
 *
 * The recommended way is the first thing shown until a voice is ready:
 * "Set up a voice for me" (`setUp`, `POST /speech/setup`) installs the Piper
 * speech engine and the best voice for the user's language, tests it and
 * switches Read aloud to it; it can take minutes the first time, so the page
 * says it is busy (`working`, which the wizard reads as `setupBusy`). Once a
 * voice works the page says so (`ready`) beside a preview, and emits
 * `voiceReady` when it was just set up.
 *
 * There is no engine drop-down. "Other voices…" (or "Change voice…" once a
 * voice is ready, `showOptions`) opens VoiceChooser.qml: the catalog's voices
 * by language, each to listen to and use, and the user's own voice file;
 * the one picked is used with Piper at once (`usePiper`). "Use the system voice instead" switches
 * to Speech Dispatcher, and is offered only when it can speak (`system`, from
 * `GET /speech/voices`); otherwise the reason and the fix are shown under it.
 * `page` is the DaemonSettings.qml store that saves each choice.
 */
SettingsSection {
    id: section
    required property var page
    readonly property var voice: page.settings?.voice || ({})
    property var system: ({ready: false, voices: [], problem: ""})
    readonly property bool usingPiper: voice.speech_engine === "piper"
    // A voice that can speak now: the Piper voice that was set up, or a system voice with a synthesizer.
    readonly property bool ready: usingPiper ? !!voice.piper_model : system.ready
    readonly property string readyName: !usingPiper ? Messages.i18n("the system voice")
        : LocalPaths.name(voice.piper_model).replace(/\.onnx$/, "")
          + (voice.piper_speaker > 0 ? " " + Messages.i18n("(speaker %1)", voice.piper_speaker + 1) : "")
    signal voiceReady()
    readonly property bool setupBusy: working
    property bool working: false
    property bool showOptions: false  // the other Piper voices are open
    // The one thing playing on this page (ReadAloudButton.qml `playback`): the other play buttons wait.
    QtObject {
        id: playback
        objectName: "readAloudPlayback"
        property string owner: ""
    }
    property string failure: ""
    title: Messages.i18n("Read aloud")
    iconName: "audio-speakers-symbolic"
    appearance: page.settings?.ui

    function save(key, value) {
        page.save(settings => { settings.voice[key] = value })
    }
    // A Piper voice picked from the other choices: Read aloud uses it (and Piper) at once.
    function usePiper(path, speaker) {
        page.save(settings => {
            settings.voice.speech_engine = "piper";
            settings.voice.piper_model = path;
            settings.voice.piper_speaker = speaker || 0;
        });
    }
    function refreshSystem() {
        page.client.request("GET", "/speech/voices", null, data => {
            system = {ready: !!data.ready, voices: data.voices || [], problem: data.problem || ""};
        }, data => { system = {ready: false, voices: [], problem: data.error || ""}; })
    }
    function setUp() {
        working = true;
        failure = "";
        page.client.request("POST", "/speech/setup", {locale: Qt.locale().name}, data => {
            working = false;
            if (data.settings) page.settings = data.settings;
            voiceReady();
        }, data => {
            working = false;
            failure = data.error || Messages.i18n("The voice could not be set up. Try again.");
        });
    }
    Component.onCompleted: refreshSystem()

    // The recommended way, first, until a voice is ready.
    ColumnLayout {
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        visible: !(section.usingPiper && section.ready)
        SetupButton {
            objectName: "setUpVoice"
            accent: section.accent
            nativeLook: section.nativeLook
            primary: true
            icon.name: "download"
            text: section.working ? Messages.i18n("Setting up the voice…") : Messages.i18n("Set up a voice for me")
            enabled: !section.working && section.page.settings?.agent?.local_only !== true
            onClicked: section.setUp()
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: section.working
                ? Messages.i18n("Downloading the speech engine and a voice, then trying it. The first time can take a few minutes.")
                : Messages.i18n("Recommended. Happy Bot downloads the Piper speech engine and a natural-sounding voice for your language (about 100 MB to download, about 250 MB on disk), checks that it speaks, and uses it. Speech is made on this computer.")
        }
    }
    RowLayout {
        objectName: "voiceReadyStatus"
        Layout.fillWidth: true
        visible: section.ready
        spacing: Kirigami.Units.smallSpacing
        Kirigami.Icon {
            source: "dialog-ok"
            color: Kirigami.Theme.positiveTextColor
            isMask: true
            Layout.preferredWidth: Kirigami.Units.iconSizes.small
            Layout.preferredHeight: Kirigami.Units.iconSizes.small
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Kirigami.Theme.positiveTextColor
            text: Messages.i18n("Voice ready: %1", section.readyName)
        }
    }
    Kirigami.InlineMessage {
        objectName: "readAloudFailure"
        Layout.fillWidth: true
        visible: !!section.failure
        type: Kirigami.MessageType.Error
        text: section.failure
    }

    RowLayout {
        Layout.fillWidth: true
        visible: section.ready
        spacing: Kirigami.Units.smallSpacing
        ReadAloudButton {
            objectName: "previewVoice"
            playback: playback
            client: section.page.client
            passage: Messages.i18n("Hello from Happy Bot. This is your reading voice.")
            label: Messages.i18n("Preview voice")
        }
        SetupButton {
            objectName: "changeVoice"
            accent: section.accent
            nativeLook: section.nativeLook
            visible: section.usingPiper
            text: section.showOptions ? Messages.i18n("Hide other voices") : Messages.i18n("Change voice…")
            onClicked: section.showOptions = !section.showOptions
        }
    }
    SetupButton {
        objectName: "otherVoices"
        accent: section.accent
        nativeLook: section.nativeLook
        visible: !(section.usingPiper && section.ready)
        text: section.showOptions ? Messages.i18n("Hide other voices") : Messages.i18n("Other voices…")
        onClicked: section.showOptions = !section.showOptions
    }

    // Other voices, by language, to listen to and use; or the user's own voice file. Loaded when opened.
    Loader {
        objectName: "piperOptions"
        Layout.fillWidth: true
        active: section.showOptions
        visible: active
        sourceComponent: VoiceChooser {
            page: section.page
            nativeLook: section.nativeLook
            accent: section.accent
            playback: playback
            onChosen: (path, speaker) => section.usePiper(path, speaker)
        }
    }

    // The desktop's own voice, only when it can speak; otherwise why not, and how to fix it.
    SetupCheckBox {
        objectName: "useSystemVoice"
        Layout.fillWidth: true
        text: Messages.i18n("Use the system voice instead")
        checked: !section.usingPiper && section.system.ready
        enabled: section.system.ready
        onToggled: section.save("speech_engine", checked ? "dispatcher" : "piper")
    }
    QQC2.Label {
        objectName: "systemVoiceProblem"
        Layout.fillWidth: true
        visible: !section.system.ready && !!section.system.problem
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: section.system.problem
    }
    Kirigami.FormLayout {
        Layout.fillWidth: true
        visible: !section.usingPiper && section.system.ready
        AssistantComboBox {
            Kirigami.FormData.label: Messages.i18n("System voice")
            nativeLook: section.nativeLook
            accent: section.accent
            Accessible.name: Messages.i18n("Speech Dispatcher voice")
            model: [Messages.i18n("System default")].concat(section.system.voices)
            displayText: section.voice.dispatcher_voice || Messages.i18n("System default")
            currentIndex: section.system.voices.indexOf(section.voice.dispatcher_voice) + 1
            onActivated: index => section.save("dispatcher_voice", index ? section.system.voices[index - 1] : "")
        }
    }
}
