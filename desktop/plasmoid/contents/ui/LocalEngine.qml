/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The settings of Happy Bot's own local chat engine, in the settings of a
 * model it runs on the setup wizard's Chat step (SetupModels.qml). They apply
 * to every model on the engine, and each change restarts a running engine
 * (src/happy_bot/local_engine.py, through `GET`/`POST /models/local-engine`):
 *
 * - Context size: how much of a conversation, Happy Bot's tools included, the
 *   model can see at once. Each size shows the memory it needs on this
 *   computer and whether that fits; one that does not fit cannot be picked.
 *   The size in use is always stated. "Use the recommended size" applies the
 *   suggestion in one press; another size is picked from the list and
 *   applied with "Use this size".
 * - Keep the model loaded: how long a model stays in memory after a reply
 *   (5 minutes, an hour, always, or freed right away), against waiting for it
 *   to load again.
 * - Memory saver: a half-size conversation cache, so a bigger context fits in
 *   the same memory for a little quality; the memory figures follow it.
 * - Graphics backend and CPU threads: what the engine uses, from the last
 *   measurement (src/happy_bot/engine_tuning.py). "Tune for this computer"
 *   measures again (`POST /models/local-engine/tune`, several minutes in the
 *   background); its
 *   progress is read every few seconds (`GET …/tune`) until it ends, and the
 *   settings are then read again.
 *
 * For a model not on the engine the daemon refuses the first read and this
 * shows nothing (`available` stays false). Once shown it stays: a change
 * waits for the engine to answer again (the daemon puts the previous
 * settings back if it does not), the controls are disabled meanwhile with
 * "Restarting the engine…", and the real values are read again afterwards,
 * after a refusal too, so a refused change snaps back. A read that fails
 * after that keeps the last values and says so. Messages show at the top of
 * this section, beside what was changed. `page` is the wizard's
 * DaemonSettings.qml store, read again after a change.
 */
ColumnLayout {
    id: context
    required property var page
    required property string name
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor

    property var info: null
    property bool available: false
    property bool applying: false
    property string message: ""
    property bool failed: false
    property var tuning: null  // the measurement in progress or just ended ({state, message, completed, total})
    readonly property bool tuningNow: tuning?.state === "working"
    readonly property var choices: info?.choices || []
    visible: available
    spacing: Kirigami.Units.smallSpacing

    function describe(choice) {
        let text = Messages.i18n("%1 tokens", Number(choice.tokens).toLocaleString(Qt.locale(), "f", 0));
        if (choice.memory_gib !== null && choice.memory_gib !== undefined)
            text += " · " + Messages.i18n("about %1 GiB of memory", choice.memory_gib);
        if (choice.tokens === info?.recommended) text += " · " + Messages.i18n("Recommended");
        if (choice.tokens === info?.current) text += " · " + Messages.i18n("In use");
        if (!choice.fits) text += " · " + Messages.i18n("too big for this computer");
        return text;
    }
    readonly property var keepChoices: [
        {value: "5m", text: Messages.i18n("5 minutes after a reply (Ollama's default)")},
        {value: "1h", text: Messages.i18n("An hour after a reply")},
        {value: "-1", text: Messages.i18n("Always, until the engine stops")},
        {value: "0", text: Messages.i18n("Free the memory right after each reply")}
    ]
    function load() {
        page.client.request("GET", "/models/local-engine?name=" + encodeURIComponent(name), null, data => {
            context.info = data;
            context.available = true;
            if (data.tune?.state === "working" && !tuneTimer.running) {
                context.tuning = data.tune;  // setup is measuring, or the page was opened again meanwhile
                tuneTimer.start();
            }
            sizes.currentIndex = context.choices.findIndex(choice => choice.tokens === data.current);
        }, data => {
            if (!context.available) return;  // not a model on the engine: nothing to show
            context.failed = true;  // shown before: keep the last values, and say why they may be stale
            context.message = data?.error || Messages.i18n("The engine's settings could not be read just now.");
        });
    }
    // `change` is any of {context, keep_alive, memory_saver}.
    function apply(change) {
        applying = true;
        message = "";
        page.client.request("POST", "/models/local-engine", change, data => {
            context.applying = false;
            context.failed = false;
            context.message = data.message || "";
            context.page.reload();
            context.load();
        }, data => {
            context.applying = false;
            context.failed = true;
            context.message = data.error || Messages.i18n("The engine settings could not be changed.");
            context.load();  // show what is really in use, so the refused choice snaps back
        });
    }
    function tune() {
        context.message = "";
        page.client.request("POST", "/models/local-engine/tune", {}, data => {
            context.tuning = data;
            tuneTimer.start();
        }, data => {
            context.failed = true;
            context.message = data?.error || Messages.i18n("The engine could not be tuned just now.");
        });
    }
    Timer {
        id: tuneTimer
        interval: 3000
        repeat: true
        onTriggered: context.page.client.request("GET", "/models/local-engine/tune", null, data => {
            context.tuning = data;
            if (data.state !== "working") {
                tuneTimer.stop();
                context.failed = data.state === "failed";
                context.message = data.message || "";
                context.load();
            }
        }, data => {})
    }
    Component.onCompleted: load()
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        visible: context.info?.weights_gib > 0
        text: [Messages.i18n("%1 GiB on disk", context.info?.weights_gib || 0),
               context.info?.loaded === true ? Messages.i18n("Loaded in memory when checked")
               : context.info?.loaded === false ? Messages.i18n("Loads on demand") : ""].filter(Boolean).join(" · ")
    }

    ClosableMessage {
        objectName: "localEngineMessage"
        Layout.fillWidth: true
        message: context.message
        type: context.failed ? Kirigami.MessageType.Error : Kirigami.MessageType.Positive
        onDismissed: context.message = ""
    }
    RowLayout {
        objectName: "localEngineRestarting"
        visible: context.applying
        spacing: Kirigami.Units.smallSpacing
        ThemedControls.BusyIndicator {
            running: context.applying
            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
        }
        QQC2.Label { text: Messages.i18n("Restarting the engine…") }
    }
    Kirigami.Heading {
        level: 5
        text: Messages.i18n("Context size")
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("How much of a conversation the model can see at once. Happy Bot's tools take about 15,000 tokens of it before you say anything. Bigger needs more memory and reads long chats more slowly.")
              + ((context.info?.memory_gib ?? 0) > 0 ? " " + Messages.i18n("This computer can give the model about %1 GiB.", context.info.memory_gib) : "")
    }
    QQC2.Label {
        objectName: "localContextInUse"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font.weight: Font.DemiBold
        text: context.info ? Messages.i18n("In use now: %1 tokens", Number(context.info.current).toLocaleString(Qt.locale(), "f", 0)) : ""
    }
    SetupButton {
        objectName: "recommendedLocalContext"
        visible: !!context.info && context.info.recommended !== context.info.current
        accent: context.accent
        nativeLook: context.nativeLook
        primary: true
        enabled: !context.applying
        text: context.applying ? Messages.i18n("Restarting the engine…")
            : Messages.i18n("Use the recommended size (%1 tokens)", Number(context.info?.recommended ?? 0).toLocaleString(Qt.locale(), "f", 0))
        onClicked: context.apply({context: context.info.recommended})
    }
    AssistantComboBox {
        id: sizes
        objectName: "localContextSize"
        Layout.fillWidth: true
        nativeLook: context.nativeLook
        accent: context.accent
        Accessible.name: Messages.i18n("Context size")
        enabled: !context.applying
        model: context.choices.map(choice => context.describe(choice))
    }
    ThemedControls.Button {
        objectName: "useLocalContext"
        readonly property var picked: context.choices[sizes.currentIndex] || null
        enabled: !context.applying && !!picked && picked.fits && picked.tokens !== context.info?.current
        text: Messages.i18n("Use this size")
        onClicked: context.apply({context: picked.tokens})
    }
    Kirigami.Heading {
        level: 5
        Layout.topMargin: Kirigami.Units.smallSpacing
        text: Messages.i18n("Keep the model loaded")
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("A loaded model answers at once but holds its memory. Once freed, the next question waits a few seconds while it loads again.")
    }
    AssistantComboBox {
        objectName: "localKeepAlive"
        Layout.fillWidth: true
        nativeLook: context.nativeLook
        accent: context.accent
        enabled: !context.applying
        Accessible.name: Messages.i18n("Keep the model loaded")
        model: context.keepChoices.map(choice => choice.text)
        currentIndex: Math.max(0, context.keepChoices.findIndex(choice => choice.value === (context.info?.keep_alive ?? "5m")))
        onActivated: index => context.apply({keep_alive: context.keepChoices[index].value})
    }
    SetupCheckBox {
        objectName: "localMemorySaver"
        Layout.topMargin: Kirigami.Units.smallSpacing
        accent: context.accent
        nativeLook: context.nativeLook
        enabled: !context.applying
        text: Messages.i18n("Memory saver")
        checked: context.info?.memory_saver === true
        onToggled: context.apply({memory_saver: checked})
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Keeps the conversation in half the memory, so a bigger context size fits, with a slight loss of quality. The memory figures above follow it.")
    }
    Kirigami.Heading {
        level: 5
        Layout.topMargin: Kirigami.Units.smallSpacing
        text: Messages.i18n("Graphics backend and CPU threads")
    }
    QQC2.Label {
        objectName: "localThreads"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: !context.info ? ""
            : context.info.tuning_summary ? context.info.tuning_summary
            : Messages.i18n("Not measured yet: the engine uses half of this computer's %1 CPU threads, which can keep the processor busy for nothing while the graphics card does the work.", context.info.cpu_threads)
    }
    RowLayout {
        objectName: "localTuning"
        visible: context.tuningNow
        spacing: Kirigami.Units.smallSpacing
        ThemedControls.BusyIndicator {
            running: context.tuningNow
            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: context.tuning?.total ? Messages.i18n("%1 (%2 of %3)…", context.tuning.message, context.tuning.completed + 1, context.tuning.total)
                                        : (context.tuning?.message ?? "") + "…"
        }
    }
    ThemedControls.Button {
        objectName: "tuneLocalEngine"
        enabled: !context.applying && !context.tuningNow
        text: Messages.i18n("Tune for this computer")
        icon.name: "speedometer"
        onClicked: context.tune()
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Measures the model on each graphics backend the engine has and with a few thread counts, and keeps the setting that answers as fast with the least CPU. Takes several minutes; asking Happy Bot something meanwhile stops it and changes nothing.")
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("These apply to every model on Happy Bot's local engine; changing one restarts it.")
    }
}
