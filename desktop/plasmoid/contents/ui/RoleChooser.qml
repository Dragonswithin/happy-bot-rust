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
 * The one-press setup for a search job (`role`: `file_search` or
 * `web_search`): the setup wizard's File search and Web search steps
 * (FirstRunSetup.qml, `guided`) and the finders' own guides (FinderSetup.qml).
 * It is the easy route; RoleEditor.qml (Settings → Advanced) stays as the
 * by-hand one.
 *
 * When shown it asks the daemon what can do the job (`POST /search/choices`,
 * src/happy_bot/search_choices.py) and lists the choices best first, the
 * recommended one marked. Each says in plain words what it does, where the
 * user's words would go, and anything missing (a program to install). A
 * choice that needs an address or a key shows a field for it, named above
 * it, with a link to where to get one and, when the field has one, a note
 * under it on what it is for. An `optional` field ("Contact (optional)" for
 * SearXNG) may stay empty; the others must be filled before the choice can
 * be used (`filled`). The source doing the job now is marked "In use"
 * (`inUse`) instead of having a button. "Use this one" sends
 * `POST /search/use` (src/happy_bot/search_setup.py), which adds the tool,
 * gives it the job and runs a test search; it can take a minute the first
 * time, so the section shows that it is busy. On success the page's settings
 * are replaced with the daemon's, the list is read again (so the new source
 * shows as in use) and `done()` is emitted; on failure the reason is shown
 * under that choice and nothing has changed.
 *
 * It holds only transient state: the choices, typed inputs and which
 * choice is being set up. Typed keys go to the daemon once and are never
 * read back.
 */
ColumnLayout {
    id: chooser

    required property var page
    required property string role

    property bool guided: false
    readonly property bool setupBusy: usingId !== ""
    property var choices: []
    property bool loading: true
    property string usingId: ""
    property var errors: ({})
    property var typed: ({})

    signal done()
    property bool closed: false  // the step was left: replies that arrive later are ignored
    Component.onDestruction: closed = true
    // The tool server doing this job now; its "connected:" choice is the one in use.
    readonly property string currentServer: page.settings?.roles?.[role]?.server || ""

    function inUse(choice) {
        return choice.id === "connected:" + currentServer;
    }

    spacing: Kirigami.Units.largeSpacing

    function load() {
        chooser.loading = true;
        chooser.page.client.request("POST", "/search/choices", { role: chooser.role }, function(data) {
            if (chooser.closed) return;
            chooser.loading = false;
            chooser.choices = (data.choices || []).filter(choice => choice.guided !== false);
            if (chooser.guided) {
                const current = chooser.choices.findIndex(choice => chooser.inUse(choice));
                sources.currentIndex = Math.max(0, current >= 0 ? current
                                                  : chooser.choices.findIndex(choice => choice.recommended));
            }
            const typed = {};
            for (const choice of chooser.choices) {
                for (const field of choice.inputs) {
                    typed[choice.id + "/" + field.name] = field.value || "";
                }
            }
            chooser.typed = typed;
        }, function(data) {
            if (chooser.closed) return;
            chooser.loading = false;
            chooser.page.report(data.error || Messages.i18n("Could not look for search tools"), true);
        });
    }

    // Every field the choice needs is filled in; an `optional` one may stay empty.
    function filled(choice) {
        return choice.inputs.every(field => field.optional
            || String(chooser.typed[choice.id + "/" + field.name] || "").trim().length > 0);
    }

    function use(choice) {
        const inputs = {};
        for (const field of choice.inputs) {
            inputs[field.name] = String(chooser.typed[choice.id + "/" + field.name] || "").trim();
        }
        chooser.usingId = choice.id;
        chooser.errors = Object.assign({}, chooser.errors, { [choice.id]: "" });
        chooser.page.client.request("POST", "/search/use", { role: chooser.role, choice: choice.id, inputs: inputs }, function(data) {
            chooser.usingId = "";
            chooser.page.settings = data.settings;
            chooser.page.report(chooser.role === "file_search"
                ? Messages.i18n("File search is set up with %1. It works.", choice.title)
                : Messages.i18n("Web search is set up with %1. It works.", choice.title), false);
            chooser.page.reload();
            chooser.load();
            chooser.done();
        }, function(data) {
            chooser.usingId = "";
            chooser.errors = Object.assign({}, chooser.errors, { [choice.id]: data.error || Messages.i18n("That did not work") });
        });
    }

    Component.onCompleted: load()

    RowLayout {
        visible: chooser.loading
        spacing: Kirigami.Units.smallSpacing

        ThemedControls.BusyIndicator {
            running: chooser.loading
            Layout.preferredWidth: Kirigami.Units.iconSizes.medium
            Layout.preferredHeight: Kirigami.Units.iconSizes.medium
        }

        QQC2.Label {
            text: chooser.role === "file_search"
                ? Messages.i18n("Looking for what can find your files…")
                : Messages.i18n("Looking for what can search the web…")
        }
    }

    QQC2.Label {
        visible: !chooser.loading && chooser.choices.length === 0
        Layout.maximumWidth: Kirigami.Units.gridUnit * 24
        wrapMode: Text.Wrap
        text: chooser.role === "file_search"
            ? Messages.i18n("No file index was found. Install KDE’s Baloo file search from your software manager if it’s missing, then check again.")
            : Messages.i18n("Web search needs internet access. If Local only is enabled in Privacy, turn it off to see web sources.")
    }

    ThemedControls.Button {
        visible: !chooser.loading && chooser.choices.length === 0
        text: Messages.i18n("Check again")
        icon.name: "view-refresh"
        onClicked: chooser.load()
    }

    AssistantComboBox {
        id: sources
        visible: chooser.guided && chooser.choices.length > 1
        Layout.fillWidth: true
        Accessible.name: Messages.i18n("Search source")
        accent: Look.assistantAccent(chooser.page.settings?.ui?.robot_mascot ?? true,
            chooser.page.settings?.ui?.robot_style || "pip", Kirigami.Theme.highlightColor)
        nativeLook: !(chooser.page.settings?.ui?.robot_mascot ?? true)
        model: chooser.choices.map(choice => choice.title)
        enabled: !chooser.setupBusy
    }
    Repeater {
        model: chooser.loading ? [] : chooser.guided ? chooser.choices.slice(Math.max(0, sources.currentIndex), Math.max(0, sources.currentIndex) + 1) : chooser.choices

        ColumnLayout {
            id: option

            required property var modelData
            readonly property bool busy: chooser.usingId === modelData.id
            readonly property string error: chooser.errors[modelData.id] || ""

            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                Kirigami.Heading {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    level: 4
                    text: option.modelData.title
                }

                QQC2.Label {
                    visible: option.modelData.recommended
                    text: Messages.i18n("Recommended")
                    color: Kirigami.Theme.positiveTextColor
                    font: Kirigami.Theme.smallFont
                }

                ThemedControls.BusyIndicator {
                    visible: option.busy
                    running: option.busy
                    Layout.preferredWidth: Kirigami.Units.iconSizes.small
                    Layout.preferredHeight: Kirigami.Units.iconSizes.small
                }

                // The source in use says so; the others offer to switch. No check mark on the button,
                // so it never looks chosen before it is pressed.
                RowLayout {
                    objectName: "sourceInUse-" + option.modelData.id
                    visible: chooser.inUse(option.modelData)
                    spacing: Kirigami.Units.smallSpacing
                    Kirigami.Icon {
                        source: "dialog-ok"
                        color: Kirigami.Theme.positiveTextColor
                        isMask: true
                        Layout.preferredWidth: Kirigami.Units.iconSizes.small
                        Layout.preferredHeight: Kirigami.Units.iconSizes.small
                    }
                    QQC2.Label {
                        text: Messages.i18n("In use")
                        color: Kirigami.Theme.positiveTextColor
                        font.weight: Font.DemiBold
                    }
                }

                ThemedControls.Button {
                    objectName: "chooseSource-" + option.modelData.id
                    visible: !chooser.inUse(option.modelData)
                    text: option.busy ? Messages.i18n("Setting up…") : Messages.i18n("Use this one")
                    icon.name: "go-next"
                    highlighted: option.modelData.recommended
                    enabled: option.modelData.ready && chooser.usingId === "" && chooser.filled(option.modelData)
                    onClicked: chooser.use(option.modelData)
                }
            }

            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: option.modelData.detail
            }

            QQC2.Label {
                visible: option.modelData.privacy.length > 0
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.7
                text: option.modelData.privacy
            }

            Repeater {
                model: option.modelData.inputs

                // A field: its name above it (it says "(optional)" when it may stay empty), the box, and
                // the field's own note under it when it has one (`help`: what it is for).
                ColumnLayout {
                    id: input
                    objectName: "choiceInput-" + key
                    Layout.fillWidth: true

                    required property var modelData
                    readonly property string key: option.modelData.id + "/" + modelData.name

                    spacing: Kirigami.Units.smallSpacing

                    QQC2.Label {
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        font.weight: Font.DemiBold
                        text: input.modelData.label
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Kirigami.Units.smallSpacing

                        ThemedControls.TextField {
                            Layout.fillWidth: true
                            placeholderText: input.modelData.optional ? Messages.i18n("Leave empty if you prefer") : input.modelData.label
                            echoMode: input.modelData.secret && !reveal.checked ? TextInput.Password : TextInput.Normal
                            text: chooser.typed[input.key] || ""
                            Accessible.name: input.modelData.label
                            Accessible.description: input.modelData.help || ""
                            onTextEdited: chooser.typed = Object.assign({}, chooser.typed, { [input.key]: text })
                        }

                        // A secret can be shown, to check what was typed on an on-screen keyboard (roadmap Phase 27).
                        ThemedControls.ToolButton {
                            id: reveal
                            objectName: "revealSecret"
                            visible: !!input.modelData.secret
                            checkable: true
                            icon.name: checked ? "password-show-off" : "password-show-on"
                            text: checked ? Messages.i18n("Hide") : Messages.i18n("Show")
                            display: QQC2.AbstractButton.IconOnly
                            AssistantToolTip { text: parent.text; visible: parent.hovered }
                        }

                        ThemedControls.Button {
                            visible: (input.modelData.help_url || "").length > 0
                            text: input.modelData.secret ? Messages.i18n("Get one") : Messages.i18n("What is this?")
                            icon.name: "internet-services"
                            onClicked: Qt.openUrlExternally(input.modelData.help_url)
                        }
                    }

                    QQC2.Label {
                        objectName: "choiceInputHelp"
                        visible: !!input.modelData.help
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        font: Kirigami.Theme.smallFont
                        opacity: 0.8
                        text: input.modelData.help || ""
                    }
                }
            }

            QQC2.Label {
                visible: option.busy
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                text: Messages.i18n("Setting it up and trying a search. The first time can take a few minutes while it downloads.")
            }

            Kirigami.InlineMessage {
                Layout.fillWidth: true
                visible: option.modelData.problem.length > 0 || option.error.length > 0
                type: option.error.length > 0 ? Kirigami.MessageType.Error : Kirigami.MessageType.Warning
                text: option.error.length > 0 ? option.error : option.modelData.problem
            }
        }
    }
}
