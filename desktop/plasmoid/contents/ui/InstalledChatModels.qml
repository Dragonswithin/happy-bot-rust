// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

ColumnLayout {
    id: list
    required property var setup
    required property color accent
    required property bool nativeLook
    property var entries: []
    property var pending: null
    property string error: ""
    property bool loading: false
    property int revision: 0

    function reload() {
        const version = ++revision;
        loading = true;
        setup.page.client.request("GET", "/models/installed", null, data => {
            if (version !== revision) return;
            entries = data.models || [];
            loading = false;
        }, data => {
            if (version !== revision) return;
            loading = false;
            error = data?.error || Messages.i18n("Could not read installed models.");
        });
    }
    function remove(entry) {
        setup.deletingModel = true;
        error = "";
        setup.page.client.request("POST", "/models/installed/delete",
            {model:entry.model, source:entry.source, digest:entry.digest}, data => {
                setup.deletingModel = false;
                pending = null;
                entries = entries.filter(item => item.source !== entry.source || item.model !== entry.model);
                setup.page.reload();
                if (!data.chat_ready) setup.chatCleared();
                setup.optionsStale();
                reload();
            }, data => {
                setup.deletingModel = false;
                error = data?.error || Messages.i18n("Could not delete the model.");
                reload();
            });
    }
    Component.onCompleted: reload()
    Connections {
        target: list.setup
        function onConfigured() { list.reload(); }
    }
    QQC2.Label {
        text: Messages.i18n("Installed models")
        font.weight: Font.DemiBold
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: !list.entries.length && !list.error
        text: list.loading ? Messages.i18n("Checking this computer…") : Messages.i18n("No local chat models found.")
    }
    Repeater {
        model: list.entries
        ColumnLayout {
            id: row
            required property var modelData
            readonly property bool confirming: list.pending?.model === modelData.model
                && list.pending.source === modelData.source && list.pending.digest === modelData.digest
            Layout.fillWidth: true
            RowLayout {
                Layout.fillWidth: true
                QQC2.Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: [row.modelData.model, row.modelData.router ? Messages.i18n("Everyday assistant")
                         : row.modelData.configured ? Messages.i18n("Set up for chat") : "",
                         row.modelData.size ? Messages.i18n("%1 GB", Number((row.modelData.size / 1e9).toFixed(1))) : "",
                         row.modelData.source === "managed" ? Messages.i18n("Happy Bot") : row.modelData.source].filter(Boolean).join(" · ")
                }
                ThemedControls.Button {
                    objectName: "deleteInstalled-" + row.modelData.model
                    visible: row.modelData.deletable && !row.confirming
                    enabled: !list.setup.setupBusy
                    text: Messages.i18n("Delete…")
                    Accessible.name: Messages.i18n("Delete %1", row.modelData.model)
                    onClicked: list.pending = row.modelData
                }
            }
            QQC2.Label {
                Layout.fillWidth: true
                visible: row.confirming || !row.modelData.deletable
                wrapMode: Text.Wrap
                text: row.confirming ? Messages.i18n("Delete the download for %1 from this computer? Apps using this copy will need it downloaded again.", row.modelData.model)
                                     : Messages.i18n("Manage this download in its local model service.")
            }
            RowLayout {
                visible: row.confirming
                enabled: !list.setup.setupBusy
                ThemedControls.Button {
                    text: Messages.i18n("Keep model")
                    objectName: "keepInstalled-" + row.modelData.model
                    onClicked: { list.pending = null; list.error = ""; }
                }
                ThemedControls.Button {
                    text: list.setup.deletingModel ? Messages.i18n("Deleting…") : Messages.i18n("Delete model")
                    objectName: "confirmDelete-" + row.modelData.model
                    onClicked: list.remove(row.modelData)
                }
            }
        }
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: !!list.error
        wrapMode: Text.Wrap
        text: list.error
    }
    ThemedControls.Button {
        visible: !!list.error
        enabled: !list.loading
        text: Messages.i18n("Check again")
        onClicked: { list.error = ""; list.reload(); }
    }
}
