/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * The Setup page's sections (ConfigSetup.qml). Everything Happy Bot can be
 * set up to do (chat models, voice typing, read aloud, file search, web
 * search, the offline library, photo search and image generation) is set up and managed only in the setup
 * wizard (FirstRunSetup.qml); this has no copy of it. It lists those steps,
 * says which are set up (from the saved settings), and opens the wizard on
 * the one chosen: the app is asked through the daemon (`POST /app/show` with
 * `setup:<step>`, as `happy-bot app setup --step` does; main.qml
 * `openSetup`). "Open setup wizard" opens its list of steps. A step this
 * system does not have yet (SharedUiPreferences `missing`) is left out.
 *
 * "Setup check" tests the AI, the search tools and the desktop connections
 * (`GET /check`) and lists what does not work with its fix.
 *
 * `page` is the page's DaemonSettings.qml store (its settings, client and
 * status line).
 */
ColumnLayout {
    id: section
    required property var page
    property var openHere: null
    spacing: Kirigami.Units.largeSpacing

    function open(step) {
        if (openHere) { openHere(step); return }
        page.client.request("POST", "/app/show", {action: step ? "setup:" + step : "setup"}, function(data) {},
            data => section.page.report(data.error || Messages.i18n("Could not open the setup wizard."), true));
    }

    SettingsSection {
        id: wizardSection
        appearance: section.page.settings?.ui
        title: Messages.i18n("Setup wizard")
        iconName: "tools-wizard"
        description: SharedUiPreferences.missing.length
            ? Messages.i18n("Everything Happy Bot can do on this computer is set up and changed in the setup wizard.")
            : Messages.i18n("Chat, voice typing, read aloud, file search, web search, the offline library, photo search and image generation are set up and changed in the setup wizard.")

        readonly property var settings: section.page.settings || ({})
        readonly property var steps: [
            {id: "chat", title: Messages.i18n("Chat"), icon: "view-conversation-balloon-symbolic",
             ready: Object.keys(settings.models || {}).length > 0},
            {id: "voice", title: Messages.i18n("Voice typing"), icon: "audio-input-microphone-symbolic",
             ready: !!settings.voice?.enabled && !!(settings.voice.base_url || settings.voice.whisper_model)},
            {id: "speech", title: Messages.i18n("Read aloud"), icon: "audio-speakers-symbolic",
             ready: settings.voice?.speech_engine === "piper" ? !!settings.voice.piper_model : settings.voice?.speech_engine === "dispatcher"},
            {id: "files", title: Messages.i18n("File search"), icon: "edit-find-symbolic",
             ready: !!settings.roles?.file_search || (settings.semantic_search?.folders || []).length > 0},
            {id: "web", title: Messages.i18n("Web search"), icon: "globe-symbolic", ready: !!settings.roles?.web_search},
            {id: "library", title: Messages.i18n("Offline library"), icon: "documentation-symbolic",
             ready: (settings.library?.books || []).length > 0},
            {id: "photos", title: Messages.i18n("Photo search"), icon: "camera-photo-symbolic", ready: !!settings.photos?.enabled},
            {id: "pictures", title: Messages.i18n("Image generation"), icon: "draw-brush-symbolic", ready: !!settings.pictures?.enabled}
        ].filter(step => !SharedUiPreferences.missing.includes(step.id))

        SetupButton {
            objectName: "openSetupWizard"
            accent: wizardSection.accent
            nativeLook: wizardSection.nativeLook
            primary: true
            text: Messages.i18n("Open setup wizard")
            icon.name: "tools-wizard"
            onClicked: section.open("")
        }

        Repeater {
            model: wizardSection.steps
            RowLayout {
                id: stepRow
                required property var modelData
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
                Kirigami.Icon {
                    objectName: "setupStepIcon-" + stepRow.modelData.id
                    source: stepRow.modelData.icon
                    fallback: stepRow.modelData.icon.replace(/-symbolic$/, "")
                    isMask: true
                    color: wizardSection.nativeLook ? Kirigami.Theme.textColor : Look.iconInk(Kirigami.Theme.textColor, wizardSection.accent)
                    Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                }
                QQC2.Label {
                    Layout.fillWidth: true
                    text: stepRow.modelData.title
                }
                QQC2.Label {
                    text: stepRow.modelData.ready ? Messages.i18n("Set up") : Messages.i18n("Not set up")
                    objectName: "setupStatus-" + stepRow.modelData.id
                    color: Look.statusInk(stepRow.modelData.ready ? Kirigami.Theme.positiveTextColor : Kirigami.Theme.disabledTextColor,
                                          Kirigami.Theme.backgroundColor, Kirigami.Theme.textColor)
                }
                ThemedControls.Button {
                    objectName: "openSetupStep-" + stepRow.modelData.id
                    text: stepRow.modelData.ready ? Messages.i18n("Change…") : Messages.i18n("Set up…")
                    Accessible.name: Messages.i18n("%1 in the setup wizard", stepRow.modelData.title)
                    onClicked: section.open(stepRow.modelData.id)
                }
            }
        }
    }

    SettingsSection {
        id: diagnostics
        appearance: section.page.settings?.ui
        title: Messages.i18n("Setup check")
        iconName: "preferences-system"
        description: Messages.i18n("Test your AI, search tools and desktop connections.")

        property bool checking: false
        property string result: ""
        property bool failed: false

        ThemedControls.Button {
            objectName: "checkEverything"
            enabled: !diagnostics.checking
            text: diagnostics.checking ? Messages.i18n("Checking…") : Messages.i18n("Check everything")
            icon.name: "checkmark"
            onClicked: {
                diagnostics.checking = true;
                diagnostics.result = "";
                section.page.client.request("GET", "/check", null, function(data) {
                    diagnostics.checking = false;
                    const problems = data.checks.filter(item => !item.ok);
                    diagnostics.failed = problems.length > 0;
                    diagnostics.result = diagnostics.failed
                        ? problems.map(item => item.name + ": " + item.detail + " " + item.fix).join("\n\n")
                        : Messages.i18n("Everything works.");
                }, function(data) {
                    diagnostics.checking = false;
                    diagnostics.failed = true;
                    diagnostics.result = data.error || Messages.i18n("The check could not run");
                });
            }
        }
        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: diagnostics.result.length > 0
            text: diagnostics.result
            type: diagnostics.failed ? Kirigami.MessageType.Error : Kirigami.MessageType.Positive
        }
    }
}
