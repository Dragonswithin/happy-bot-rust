/* SPDX-License-Identifier: MIT */

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

SettingsSection {
    id: section
    required property var page
    required property bool instructionsSaved
    property var facts: page.settings?.agent?.remembered_facts || []
    property var editing: null
    property var deleting: null
    property bool busy: false
    property int revision: 0
    readonly property var legacy: (page.settings?.agent?.instructions || "").split("\n")
        .filter((line, index, lines) => line.startsWith("- ") && lines.indexOf(line) === index
            && lines.lastIndexOf(line) === index)
    readonly property var suggestions: [
        { key: "name", label: Messages.i18n("Preferred name") },
        { key: "language", label: Messages.i18n("Reply language"), options: [
            ["Arabic", Messages.i18n("Arabic")], ["Chinese (Simplified)", Messages.i18n("Chinese (Simplified)")],
            ["Chinese (Traditional)", Messages.i18n("Chinese (Traditional)")], ["Dutch", Messages.i18n("Dutch")],
            ["English", Messages.i18n("English")], ["French", Messages.i18n("French")], ["German", Messages.i18n("German")],
            ["Hindi", Messages.i18n("Hindi")], ["Italian", Messages.i18n("Italian")], ["Japanese", Messages.i18n("Japanese")],
            ["Korean", Messages.i18n("Korean")], ["Polish", Messages.i18n("Polish")], ["Portuguese", Messages.i18n("Portuguese")],
            ["Russian", Messages.i18n("Russian")], ["Spanish", Messages.i18n("Spanish")], ["Turkish", Messages.i18n("Turkish")],
            ["Ukrainian", Messages.i18n("Ukrainian")]
        ] },
        { key: "units", label: Messages.i18n("Measurement units"), options: [
            ["Metric", Messages.i18n("Metric")], ["US customary", Messages.i18n("US customary")], ["Imperial", Messages.i18n("Imperial")]
        ] }
    ]
    readonly property var shown: facts.filter(fact => !fact.prompt
        && fact.text.toLowerCase().includes(search.text.trim().toLowerCase()))

    appearance: page.settings?.ui
    title: Messages.i18n("Remembered facts")
    iconName: "document-properties"
    description: Messages.i18n("Every field is optional. Local-only facts stay with models on this computer. Other facts can be sent to hosted models when Application context allows it.")

    function refresh() {
        if (!visible || busy || !page.settings)
            return;
        const request = ++revision;
        page.client.request("GET", "/memory", null, data => {
            if (section && section.revision === request
                    && JSON.stringify(section.facts) !== JSON.stringify(data.facts))
                section.facts = data.facts;
        }, () => {});
    }

    function change(action, old, fact, localOnly = true, prompt = "") {
        if (busy)
            return;
        revision++;
        busy = true;
        page.client.request("POST", "/memory", { action, old, fact, local_only: localOnly, prompt }, data => {
            if (!section) return;
            facts = data.settings.agent.remembered_facts;
            page.settings = data.settings;
            editing = null;
            deleting = null;
            entry.clear();
            localCheck.checked = true;
            busy = false;
            page.report(Messages.i18n("Saved."), false);
        }, data => {
            if (!section) return;
            busy = false;
            page.report(data.error || Messages.i18n("Could not save the remembered fact."), true);
            refresh();
        });
    }

    onVisibleChanged: refresh()
    Timer {
        running: section.visible
        interval: 3000
        repeat: true
        onTriggered: section.refresh()
    }

    Repeater {
        model: section.suggestions
        delegate: ColumnLayout {
            id: guided
            required property var modelData
            readonly property var saved: section.facts.find(fact => fact.prompt === modelData.key) ?? null
            readonly property var options: {
                const choices = modelData.options ?? [];
                return saved && !choices.some(choice => choice[0] === saved.text)
                    ? [...choices, [saved.text, saved.text]] : choices;
            }
            readonly property string value: modelData.options
                ? options[picker.currentIndex - 1]?.[0] ?? "" : answer.text.trim()
            readonly property bool confirming: saved !== null && section.deleting?.prompt === modelData.key
            Layout.fillWidth: true

            function restore() {
                answer.text = saved?.text ?? "";
                picker.currentIndex = options.findIndex(choice => choice[0] === saved?.text) + 1;
                guidedPrivacy.checked = saved?.local_only ?? true;
            }

            Component.onCompleted: restore()
            onSavedChanged: restore()

            GridLayout {
                Layout.fillWidth: true
                // Use the card's available width. The grid measures itself using its current columns.
                columns: section.availableWidth >= Kirigami.Units.gridUnit * 29 ? 4 : 2

                QQC2.Label {
                    text: guided.modelData.label
                    Layout.preferredWidth: Kirigami.Units.gridUnit * 7
                    wrapMode: Text.Wrap
                }

                ThemedControls.TextField {
                    id: answer
                    objectName: "rememberedFact-" + guided.modelData.key
                    visible: !guided.modelData.options
                    Layout.preferredWidth: Kirigami.Units.gridUnit * 9
                    Layout.maximumWidth: Kirigami.Units.gridUnit * 10
                    Accessible.name: guided.modelData.label
                    placeholderText: Messages.i18n("Optional")
                    maximumLength: 500
                    onAccepted: if (saveAnswer.enabled) saveAnswer.clicked()
                }

                AssistantComboBox {
                    id: picker
                    objectName: "rememberedFactChoice-" + guided.modelData.key
                    visible: !!guided.modelData.options
                    Layout.preferredWidth: Kirigami.Units.gridUnit * 9
                    nativeLook: section.nativeLook
                    accent: section.accent
                    Accessible.name: guided.modelData.label
                    model: [Messages.i18n("Unspecified"), ...guided.options.map(choice => choice[1])]
                }

                SetupCheckBox {
                    id: guidedPrivacy
                    objectName: "rememberedFactPrivacy-" + guided.modelData.key
                    text: Messages.i18n("Local only")
                    Accessible.name: Messages.i18n("Local only for %1", guided.modelData.label)
                }

                RowLayout {
                    spacing: Kirigami.Units.smallSpacing

                    ThemedControls.Button {
                        id: saveAnswer
                        objectName: "saveRememberedFact-" + guided.modelData.key
                        text: Messages.i18n("Save")
                        Accessible.name: Messages.i18n("Save %1", guided.modelData.label)
                        enabled: !section.busy && (guided.value !== (guided.saved?.text ?? "")
                            || (!!guided.value && guidedPrivacy.checked !== guided.saved?.local_only))
                        onClicked: {
                            if (!guided.value)
                                section.deleting = guided.saved;
                            else
                                section.change(guided.saved ? "edit" : "add", guided.saved, guided.value,
                                    guidedPrivacy.checked, guided.modelData.key);
                        }
                    }

                    ThemedControls.ToolButton {
                        icon.name: "edit-delete"
                        Accessible.name: Messages.i18n("Clear %1", guided.modelData.label)
                        visible: guided.saved !== null
                        enabled: !section.busy
                        onClicked: section.deleting = guided.saved
                    }
                }
            }

            RowLayout {
                visible: guided.confirming
                Layout.fillWidth: true
                QQC2.Label {
                    text: Messages.i18n("Clear %1?", guided.modelData.label)
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                }
                ThemedControls.Button {
                    text: Messages.i18n("Cancel")
                    onClicked: { section.deleting = null; guided.restore(); }
                }
                ThemedControls.Button {
                    text: Messages.i18n("Clear")
                    enabled: !section.busy
                    onClicked: section.change("delete", guided.saved, "")
                }
            }
        }
    }

    ThemedControls.TextField {
        id: search
        objectName: "rememberedFactsSearch"
        Layout.fillWidth: true
        Accessible.name: Messages.i18n("Search remembered facts")
        placeholderText: Messages.i18n("Search remembered facts")
    }

    RowLayout {
        Layout.fillWidth: true
        ThemedControls.TextField {
            id: entry
            objectName: "rememberedFactEntry"
            Layout.fillWidth: true
            enabled: !section.busy
            Accessible.name: section.editing ? Messages.i18n("Edit fact") : Messages.i18n("New fact")
            placeholderText: section.editing ? Messages.i18n("Edit fact") : Messages.i18n("New fact")
            maximumLength: 500
            onAccepted: if (store.enabled) store.clicked()
        }
        ThemedControls.Button {
            id: store
            text: section.editing ? Messages.i18n("Save fact") : Messages.i18n("Add fact")
            icon.name: section.editing ? "document-save" : "list-add"
            enabled: entry.text.trim().length > 0 && !section.busy && !!section.page.settings
            onClicked: section.change(section.editing ? "edit" : "add", section.editing, entry.text, localCheck.checked)
        }
        ThemedControls.Button {
            visible: section.editing !== null
            enabled: !section.busy
            text: Messages.i18n("Cancel")
            onClicked: { section.editing = null; localCheck.checked = true; entry.clear(); entry.forceActiveFocus(); }
        }
    }

    SetupCheckBox {
        id: localCheck
        text: Messages.i18n("Local only for this fact")
        checked: true
    }

    QQC2.Label {
        visible: section.shown.length === 0
        text: search.text ? Messages.i18n("No matching facts.") : Messages.i18n("No facts saved yet.")
        opacity: 0.7
    }

    Repeater {
        model: section.shown
        delegate: ColumnLayout {
            id: row
            required property var modelData
            Layout.fillWidth: true
            RowLayout {
                Layout.fillWidth: true
                QQC2.Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: row.modelData.text
                }
                ThemedControls.ToolButton {
                    icon.name: "document-edit"
                    Accessible.name: Messages.i18n("Edit %1", row.modelData.text)
                    enabled: !section.busy
                    onClicked: {
                        section.editing = row.modelData;
                        localCheck.checked = row.modelData.local_only;
                        section.deleting = null;
                        entry.text = row.modelData.text;
                        entry.forceActiveFocus();
                        entry.selectAll();
                    }
                }
                ThemedControls.ToolButton {
                    icon.name: "edit-delete"
                    objectName: "deleteRememberedFact"
                    Accessible.name: Messages.i18n("Delete %1", row.modelData.text)
                    enabled: !section.busy
                    onClicked: section.deleting = row.modelData
                }
            }
            SetupCheckBox {
                text: Messages.i18n("Local only")
                Accessible.name: Messages.i18n("Local only for %1", row.modelData.text)
                checked: row.modelData.local_only
                enabled: !section.busy
                onClicked: {
                    const next = checked;
                    checked = Qt.binding(() => row.modelData.local_only);
                    section.change("edit", row.modelData, row.modelData.text, next);
                }
            }
            RowLayout {
                Layout.fillWidth: true
                visible: section.deleting?.text === row.modelData.text && section.deleting?.prompt === row.modelData.prompt
                QQC2.Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: Messages.i18n("Delete this remembered fact?")
                }
                ThemedControls.Button { text: Messages.i18n("Cancel"); onClicked: section.deleting = null }
                ThemedControls.Button {
                    text: Messages.i18n("Delete")
                    objectName: "confirmRememberedFactDelete"
                    enabled: !section.busy
                    onClicked: section.change("delete", row.modelData, "")
                }
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        visible: section.legacy.length > 0
        enabled: section.instructionsSaved && !section.busy
        AssistantComboBox {
            id: oldLine
            Layout.fillWidth: true
            currentIndex: -1
            displayText: currentIndex < 0 ? Messages.i18n("Choose a fact from Your instructions") : currentText
            Accessible.name: Messages.i18n("Fact in Your instructions")
            model: section.legacy
        }
        ThemedControls.Button {
            text: Messages.i18n("Move to facts")
            enabled: oldLine.currentIndex >= 0
            onClicked: section.change("move", oldLine.currentText, "")
        }
    }
}
