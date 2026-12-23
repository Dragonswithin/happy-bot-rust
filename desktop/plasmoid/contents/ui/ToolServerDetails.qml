/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

import "commandLine.js" as CommandLine

/**
 * Every stored property of one connected tool server, shown when its row on
 * Settings → Advanced (AdvancedTools.qml) is expanded: whether it runs (`enabled`), whether the user
 * vouches that it only looks things up (`read_only`), the command that
 * starts it (`command` and `args`, edited as one line through
 * commandLine.js) and its environment (`env`, secret values, through
 * PairsEditor.qml), or for a server reached over HTTP its address (`url`)
 * and headers (`headers`, secret like the environment), and which of its tools the assistant may use (`tools`:
 * null for all, else a list of names). "Load its tools only when needed" (`on_demand`) keeps its tools out
 * of every request: the assistant lists and calls them through two fixed tools (tools/mcp_bridge.py), so
 * nothing is lost and requests stay short. "Ask before each call" (`approve_each_call`, for a server that
 * is not read-only) off runs calls at once, except one that saves or exports over an existing file.
 *
 * The tool list is fetched from the running server (`GET
 * /tools/servers?name=`), which starts it, so it is only loaded when the
 * user chooses to pick tools, and not for a server that is switched off.
 *
 * Every change is saved at once through `page.save`; this component keeps
 * only the fetched tool list.
 */
ColumnLayout {
    id: details

    required property var page
    required property string name
    required property var entry

    property var pendingEnvironment: null
    property var tools: []
    property bool loading: false
    property string loadError: ""

    spacing: Kirigami.Units.smallSpacing

    function update(mutate) {
        const name = details.name;
        details.page.save(function(settings) { mutate(settings.tool_servers[name]); });
    }

    /** Fetches the server's tools; `then(tools)` runs only when the listing worked. */
    function loadTools(then) {
        details.loading = true;
        details.loadError = "";
        details.page.client.request("GET", "/tools/servers?name=" + encodeURIComponent(details.name), null, function(data) {
            details.loading = false;
            const found = (data.servers || [])[0];
            details.tools = found ? found.tools : [];
            details.loadError = found ? found.error : "";
            if (then && details.loadError.length === 0) {
                then(details.tools);
            }
        }, function(data) {
            details.loading = false;
            details.loadError = data.error || Messages.i18n("Could not list its tools");
        });
    }

    Component.onCompleted: {
        if (details.entry.tools !== null && details.entry.enabled) {
            details.loadTools();
        }
    }

    ThemedControls.Switch {
        text: Messages.i18n("Running")
        checked: details.entry.enabled
        onToggled: details.update(server => { server.enabled = checked; })
    }

    SetupCheckBox {
        text: Messages.i18n("This server only reads information")
        checked: details.entry.read_only
        onToggled: details.update(server => { server.read_only = checked; })
    }

    QQC2.Label {
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        text: Messages.i18n("Trust this server for read-only use. Otherwise each tool call requires one-time approval.")
    }

    SetupCheckBox {
        objectName: "approveEachCall"
        visible: !details.entry.read_only
        text: Messages.i18n("Ask before each call")
        checked: details.entry.approve_each_call !== false
        onToggled: details.update(server => { server.approve_each_call = checked; })
    }

    SetupCheckBox {
        objectName: "onDemand"
        text: Messages.i18n("Load its tools only when needed")
        checked: details.entry.on_demand === true
        onToggled: details.update(server => { server.on_demand = checked; })
    }

    QQC2.Label {
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        text: Messages.i18n("Keeps every request short: Happy Bot looks its tools up when a request needs them. Nothing is lost.")
    }

    readonly property bool remote: (details.entry.url || "").length > 0

    QQC2.Label {
        text: details.remote ? Messages.i18n("Address:") : Messages.i18n("Start command:")
    }

    ThemedControls.TextField {
        visible: details.remote
        Layout.fillWidth: true
        text: details.entry.url || ""
        onEditingFinished: {
            const wanted = text.trim();
            if (wanted !== details.entry.url) {
                details.update(server => { server.url = wanted; });
            }
        }
    }

    ThemedControls.TextField {
        visible: !details.remote
        Layout.fillWidth: true
        readonly property bool windows: Qt.platform.os === "windows"
        text: CommandLine.join(details.entry.command, details.entry.args, windows)
        onEditingFinished: {
            const words = CommandLine.split(text, windows);
            if (words.length === 0 || CommandLine.join(words[0], words.slice(1), windows)
                    === CommandLine.join(details.entry.command, details.entry.args, windows)) {
                return;
            }
            details.update(server => { server.command = words[0]; server.args = words.slice(1); });
        }
    }

    QQC2.Label {
        text: details.remote ? Messages.i18n("Headers:") : Messages.i18n("Environment:")
    }

    PairsEditor {
        Layout.fillWidth: true
        visible: !details.remote
        pairs: details.pendingEnvironment ?? details.entry.env
        namePlaceholder: Messages.i18n("Variable")
        onEdited: changed => { details.pendingEnvironment = changed; }
    }

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        text: details.remote
            ? Messages.i18n("Changing the service origin clears saved headers.")
            : Messages.i18n("Changing the command, arguments, or environment clears inherited values. Enter all values you want to use together.")
    }

    ThemedControls.Button {
        visible: !details.remote && details.pendingEnvironment !== null
        text: Messages.i18n("Save environment")
        onClicked: {
            const environment = details.pendingEnvironment;
            details.update(server => { server.env = environment; });
            details.pendingEnvironment = null;
        }
    }

    PairsEditor {
        Layout.fillWidth: true
        visible: details.remote
        pairs: details.entry.headers || ({})
        namePlaceholder: Messages.i18n("Header, e.g. Authorization")
        onEdited: changed => details.update(server => { server.headers = changed; })
    }

    SetupCheckBox {
        text: Messages.i18n("Let the assistant use all of its tools")
        enabled: details.entry.enabled && !details.loading
        checked: details.entry.tools === null
        onToggled: {
            if (checked) {
                details.update(server => { server.tools = null; });
            } else {
                // Start from every tool allowed, so nothing changes until the user unticks one.
                details.loadTools(tools => {
                    const names = tools.map(tool => tool.name);
                    details.update(server => { server.tools = names; });
                });
            }
        }
    }

    QQC2.Label {
        visible: !details.entry.enabled
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Switch it on to choose which of its tools the assistant may use.")
        opacity: 0.7
    }

    ThemedControls.BusyIndicator {
        running: details.loading
        visible: running
        Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
        Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
    }

    QQC2.Label {
        visible: details.loadError.length > 0
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        wrapMode: Text.Wrap
        text: details.loadError
        color: Kirigami.Theme.negativeTextColor
    }

    Repeater {
        model: details.entry.tools !== null && details.entry.enabled ? details.tools : []

        // Each tool with what it does written under it, not in a hover tooltip, so a finger reads it before
        // allowing it (roadmap Phase 27).
        ColumnLayout {
            id: toolRow
            required property var modelData
            Layout.leftMargin: Kirigami.Units.gridUnit
            Layout.fillWidth: true
            spacing: 0
            SetupCheckBox {
                readonly property var modelData: toolRow.modelData
                text: String(modelData.name).replace(/_/g, " ")
                checked: details.entry.tools !== null && details.entry.tools.indexOf(modelData.name) !== -1
                onToggled: {
                    const toolName = modelData.name;
                    const wanted = checked;
                    details.update(server => {
                        const allowed = (server.tools || []).filter(item => item !== toolName);
                        server.tools = wanted ? allowed.concat([toolName]) : allowed;
                    });
                }
            }
            QQC2.Label {
                objectName: "toolDescription"
                visible: text.length > 0
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                Layout.leftMargin: Look.touchTarget
                text: toolRow.modelData.description || ""
                textFormat: Text.PlainText
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.75
            }
        }
    }
}
