/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import QtCore as QtCore
import QtQuick.Dialogs as Dialogs
import org.kde.kirigami as Kirigami

/**
 * "Choose a voice" on the Read aloud page (SetupReadAloud.qml, under "Other
 * voices…" or "Change voice…"): the Piper voices for one language at a time
 * (`GET /speech/catalog`, src/happy_bot/read_aloud.py `voice_catalog`), the
 * user's own language first. Each voice says who it is (the speaker's name),
 * where it is from, its quality in words, its download size and whether it is
 * recommended, in use or already downloaded. A voice pack holds several
 * speakers: its row has a Speaker list (`speakerLabel` turns the catalog's
 * names, codes and "M"/"F" into plain words). "Listen" plays the official
 * sample of the voice, or of the chosen speaker, without downloading it
 * (`POST /speech/sample`, through ReadAloudButton.qml); "Use this voice"
 * downloads it when needed (`POST /speech/piper-voices`) and emits `chosen`
 * with its file and speaker number, which the page saves as the voice to use.
 *
 * Below the list, "Your own voice file" is for a Piper voice the user already
 * has (a .onnx file with its .onnx.json beside it); it also emits `chosen`.
 * `page` is the page's DaemonSettings.qml store, whose client makes the
 * requests; nothing here saves settings itself.
 */
ColumnLayout {
    id: chooser
    required property var page
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    signal chosen(string path, int speaker)
    property QtObject playback: null  // the page's shared playback: one Listen or Preview at a time

    property var catalog: null
    property string family: ""
    property bool loading: false
    property string failure: ""
    property string downloading: ""  // the voice being downloaded, by key
    readonly property var voiceSettings: page.settings?.voice || ({})
    readonly property string inUse: voiceSettings.speech_engine === "piper"
        ? String(voiceSettings.piper_model || "").split("/").pop().replace(/\.onnx$/, "") : ""
    readonly property var languages: catalog?.languages || []
    // This language's voices: the recommended one first, then the better qualities, then by name.
    readonly property var shown: (catalog?.voices || []).filter(voice => voice.family === family).sort((a, b) =>
        (b.key === catalog.recommended) - (a.key === catalog.recommended)
        || rank(b.quality) - rank(a.quality) || a.name.localeCompare(b.name) || a.key.localeCompare(b.key))
    spacing: Kirigami.Units.largeSpacing

    function rank(quality) {
        return ["x_low", "low", "medium", "high"].indexOf(quality);
    }
    function qualityText(quality) {
        return {x_low: Messages.i18n("basic quality, smallest"), low: Messages.i18n("basic quality"), medium: Messages.i18n("good quality"),
                high: Messages.i18n("best quality, largest")}[quality] || quality;
    }
    function speakerLabel(name) {
        const words = {m: Messages.i18n("Male"), f: Messages.i18n("Female"), male: Messages.i18n("Male"), female: Messages.i18n("Female")};
        const known = words[String(name).toLowerCase()];
        if (known) return known;
        return /\d/.test(name) ? Messages.i18n("Speaker %1", name) : name.charAt(0).toUpperCase() + name.slice(1);
    }
    function title(voice) {
        return voice.name.split("_").map(word => word.charAt(0).toUpperCase() + word.slice(1)).join(" ");
    }
    function load() {
        loading = true;
        failure = "";
        page.client.request("GET", "/speech/catalog?locale=" + encodeURIComponent(Qt.locale().name), null, data => {
            loading = false;
            catalog = data;
            if (!family) family = data.language;
        }, data => {
            loading = false;
            failure = data.error || Messages.i18n("The voice list could not be loaded. Check the internet connection.");
        });
    }
    function use(voice, speaker) {
        downloading = voice.key;
        failure = "";
        page.client.request("POST", "/speech/piper-voices", {voice: voice.key}, data => {
            downloading = "";
            if (catalog) catalog = Object.assign({}, catalog, {voices: catalog.voices.map(item =>
                item.key === voice.key ? Object.assign({}, item, {downloaded: true}) : item)});
            chosen(data.path, speaker);
        }, data => {
            downloading = "";
            failure = data.error || Messages.i18n("The voice could not be downloaded. Try again.");
        });
    }
    Component.onCompleted: load()

    Kirigami.Heading {
        level: 4
        text: Messages.i18n("Choose a voice")
    }
    RowLayout {
        Layout.fillWidth: true
        visible: chooser.languages.length > 0
        QQC2.Label { text: Messages.i18n("Language:") }
        AssistantComboBox {
            objectName: "voiceLanguage"
            Layout.fillWidth: true
            nativeLook: chooser.nativeLook
            accent: chooser.accent
            Accessible.name: Messages.i18n("Voice language")
            model: chooser.languages.map(language => language.name)
            currentIndex: chooser.languages.findIndex(language => language.family === chooser.family)
            onActivated: index => chooser.family = chooser.languages[index].family
        }
    }
    QQC2.Label {
        visible: chooser.loading
        text: Messages.i18n("Loading the voices…")
    }
    Kirigami.InlineMessage {
        objectName: "voiceChooserFailure"
        Layout.fillWidth: true
        visible: !!chooser.failure
        type: Kirigami.MessageType.Error
        text: chooser.failure
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: chooser.shown.length > 0
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Listen plays a short sample from the Piper project without downloading the voice. Speech itself is always made on this computer.")
    }
    Repeater {
        model: chooser.shown
        RowLayout {
            id: row
            required property var modelData
            readonly property bool current: modelData.key === chooser.inUse
            readonly property bool pack: modelData.speakers > 1
            // The speaker picked in this pack: the one in use when this is the current voice, else the first.
            property int speaker: current ? (chooser.voiceSettings.piper_speaker || 0) : 0
            readonly property bool speakerInUse: current && (!pack || speaker === (chooser.voiceSettings.piper_speaker || 0))
            objectName: "voice-" + modelData.key
            Layout.fillWidth: true
            spacing: Kirigami.Units.largeSpacing
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 0
                QQC2.Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    font.weight: Font.DemiBold
                    text: chooser.title(row.modelData)
                        + (row.modelData.key === chooser.catalog?.recommended ? " · " + Messages.i18n("Recommended") : "")
                        + (row.current ? " · " + Messages.i18n("In use") : row.modelData.downloaded ? " · " + Messages.i18n("Downloaded") : "")
                }
                QQC2.Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    font: Kirigami.Theme.smallFont
                    opacity: 0.8
                    text: Messages.i18n("%1 (%2) · %3 · %4 MB", row.modelData.language, row.modelData.country,
                               chooser.qualityText(row.modelData.quality), Math.ceil(row.modelData.bytes / 1000000))
                        + (row.pack ? " · " + Messages.i18n("%1 voices in one: pick one", row.modelData.speakers) : "")
                }
                RowLayout {
                    visible: row.pack
                    Layout.fillWidth: true
                    QQC2.Label { text: Messages.i18n("Speaker:") }
                    AssistantComboBox {
                        objectName: "speaker-" + row.modelData.key
                        Layout.fillWidth: true
                        nativeLook: chooser.nativeLook
                        accent: chooser.accent
                        Accessible.name: Messages.i18n("Speaker in %1", chooser.title(row.modelData))
                        model: (row.modelData.speaker_names || []).map(name => chooser.speakerLabel(name))
                        currentIndex: row.speaker
                        onActivated: index => row.speaker = index
                    }
                }
            }
            ReadAloudButton {
                objectName: "listen-" + row.modelData.key
                playback: chooser.playback
                client: chooser.page.client
                endpoint: "/speech/sample"
                request: ({voice: row.modelData.key, speaker: row.speaker})
                label: Messages.i18n("Listen")
                stopLabel: Messages.i18n("Stop")
            }
            SetupButton {
                objectName: "useVoice-" + row.modelData.key
                accent: chooser.accent
                nativeLook: chooser.nativeLook
                enabled: !row.speakerInUse && !chooser.downloading
                text: row.speakerInUse ? Messages.i18n("In use")
                    : chooser.downloading === row.modelData.key ? Messages.i18n("Downloading…")
                    : row.modelData.downloaded ? Messages.i18n("Use this voice")
                    : Messages.i18n("Download and use (%1 MB)", Math.ceil(row.modelData.bytes / 1000000))
                onClicked: chooser.use(row.modelData, row.speaker)
            }
        }
    }

    Kirigami.Separator { Layout.fillWidth: true }
    Kirigami.Heading {
        level: 4
        text: Messages.i18n("Your own voice file")
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Already have a Piper voice, one you downloaded elsewhere or made yourself? Choose its .onnx file; its .onnx.json file must be beside it.")
    }
    SetupButton {
        objectName: "useVoiceFile"
        accent: chooser.accent
        nativeLook: chooser.nativeLook
        text: Messages.i18n("Use a voice file…")
        onClicked: picker.open()
    }
    Dialogs.FileDialog {
        // A chooser is an ordinary window: belong to Happy Bot's own window, and let it step below
        // the chooser while open (PositionedWindow.qml). Not set by default for a dialog inside an item.
        parentWindow: chooser.Window.window
        onVisibleChanged: parentWindow?.chooserVisible?.(visible)
        id: picker
        currentFolder: QtCore.StandardPaths.writableLocation(QtCore.StandardPaths.GenericDataLocation) + "/happy-bot/voices"
        title: Messages.i18n("Choose a Piper voice file")
        nameFilters: [Messages.i18n("Piper voices (*.onnx)")]
        onAccepted: chooser.chosen(decodeURIComponent(String(selectedFile).replace(/^file:\/\//, "")), 0)
    }
}
