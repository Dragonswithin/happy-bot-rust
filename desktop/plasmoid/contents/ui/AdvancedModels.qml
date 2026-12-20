// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts

SettingsSection {
    id: section
    required property var page
    property bool testing: false
    property var costs: ({})
    appearance: page.settings?.ui
    title: Messages.i18n("Model connections and overrides")
    iconName: "configure"
    Component.onCompleted: page.client.request("GET", "/spend", null,
        data => section.costs = data.models || {}, () => {})
    Repeater {
        model: Object.keys(section.page.settings?.models || {}).sort()
        ColumnLayout {
            id: row
            required property string modelData
            Layout.fillWidth: true
            ThemedControls.Button {
                id: edit
                text: row.modelData
                icon.name: "configure"
                checkable: true
            }
            Loader {
                Layout.fillWidth: true
                active: edit.checked
                visible: active
                sourceComponent: ModelDetails {
                    showHandoff: section.page.settings?.auto_rank_models === false || !Object.values(section.page.settings?.models || {}).some(model => model.chat_router)
                    page: section.page
                    name: row.modelData
                    online: !/^https?:\/\/(127\.[0-9.]+|localhost|\[::1\])(:|\/|$)/.test(section.page.settings?.models[name]?.base_url || "")
                    spent: section.costs[name]?.cost === null ? Messages.i18n("Unknown")
                        : section.costs[name]?.cost > 0 ? Number(section.costs[name].cost).toFixed(2) : ""
                    ownServer: section.page.settings?.models[name]?.own_server === true
                }
            }
        }
    }
    SetupButton {
        id: add
        objectName: "addCustomModel"
        accent: section.accent
        nativeLook: section.nativeLook
        text: Messages.i18n("Add a custom OpenAI-compatible service…")
        icon.name: "list-add"
        checkable: true
    }
    ModelConnectionForm {
        visible: add.checked
        accent: section.accent
        nativeLook: section.nativeLook
        busy: section.testing
        localOnly: section.page.settings?.agent?.local_only === true
        manualOrder: section.page.settings?.auto_rank_models === false
        onSubmitted: (body, job) => {
            section.testing = true;
            section.page.client.request("POST", "/models/use", Object.assign({job}, body), function(data) {
                section.testing = false;
                section.page.report(data.message, data.passed === false);
                section.page.reload();
            }, function(data) {
                section.testing = false;
                section.page.report(data.error || Messages.i18n("Could not add this model."), true);
            });
        }
    }
}
