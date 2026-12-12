/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

ColumnLayout {
    id: section
    spacing: Kirigami.Units.largeSpacing

    required property var page

    readonly property var servers: page.settings ? page.settings.tool_servers : ({})
    readonly property var serverNames: Object.keys(servers).sort()
    property var found: []
    property bool scanning: false
    property bool scanned: false
    property bool addingByHand: false

    function readable(name) {
        return String(name || "").replace(/_/g, " ");
    }

    function scan() {
        section.addingByHand = false;
        section.scanning = true;
        section.page.client.request("POST", "/tools/scan", {}, function(data) {
            section.scanning = false;
            section.scanned = true;
            section.found = data.servers || [];
        }, function(data) {
            section.scanning = false;
            section.page.report(data.error || Messages.i18n("Could not look for tools"), true);
        });
    }

    function adopt(server) {
        section.page.client.request("POST", "/tools/import", {
            name: server.name, source_path: server.source_path, launch_id: server.launch_id, read_only: false
        }, function(data) {
            section.found = section.found.filter(item => item.launch_id !== server.launch_id);
            section.page.settings = data.settings;
            section.page.report(Messages.i18n("Added %1.", section.readable(server.name)), false);
        }, function(data) {
            section.page.report(data.error || Messages.i18n("Could not add %1", server.name), true);
        });
    }

    Repeater {
        model: ["file_search", "web_search"]
        SettingsSection {
            id: binding
            required property string modelData
            appearance: section.page.settings?.ui
            title: binding.modelData === "file_search" ? Messages.i18n("File search connection") : Messages.i18n("Web search connection")
            iconName: "configure"
            ThemedControls.Button {
                id: edit
                text: Messages.i18n("Configure connection…")
                checkable: true
            }
            Loader {
                Layout.fillWidth: true
                active: edit.checked
                visible: active
                sourceComponent: RoleEditor {
                    page: section.page
                    role: binding.modelData
                    config: section.page.settings?.roles?.[binding.modelData]
                    onSaved: edit.checked = false
                }
            }
        }
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: Messages.i18n("Connected tools")
        iconName: "plugins"

        QQC2.Label {
            visible: section.serverNames.length === 0
            text: Messages.i18n("No tools connected yet.")
            opacity: 0.7
        }

        Repeater {
            model: section.serverNames

            ColumnLayout {
                id: connected

                required property string modelData
                readonly property var entry: section.servers[modelData]
                property bool open: false

                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                RowLayout {
                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing

                    Kirigami.Icon {
                        source: "plugins"
                        Layout.preferredWidth: Kirigami.Units.iconSizes.small
                        Layout.preferredHeight: Kirigami.Units.iconSizes.small
                    }

                    QQC2.Label {
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        text: section.readable(connected.modelData)
                        opacity: connected.entry !== undefined && !connected.entry.enabled ? 0.5 : 1
                    }

                    QQC2.Label {
                        text: connected.entry === undefined ? ""
                            : !connected.entry.enabled ? Messages.i18n("switched off")
                            : connected.entry.read_only ? Messages.i18n("look-up only") : ""
                        font: Kirigami.Theme.smallFont
                        opacity: 0.6
                    }

                    ThemedControls.ToolButton {
                        icon.name: "configure"
                        text: Messages.i18n("Settings for %1", section.readable(connected.modelData))
                        display: QQC2.AbstractButton.IconOnly
                        checkable: true
                        checked: connected.open
                        AssistantToolTip {
                            text: parent.text
                            visible: parent.hovered
                        }
                        onToggled: connected.open = checked
                    }

                    ThemedControls.ToolButton {
                        icon.name: "window-close"
                        text: Messages.i18n("Disconnect %1", section.readable(connected.modelData))
                        display: QQC2.AbstractButton.IconOnly
                        AssistantToolTip {
                            text: parent.text
                            visible: parent.hovered
                        }
                        onClicked: {
                            const name = connected.modelData;
                            section.page.save(function(settings) {
                                delete settings.tool_servers[name];
                                for (const role of Object.keys(settings.roles)) {
                                    if (settings.roles[role].server === name) {
                                        delete settings.roles[role];
                                    }
                                }
                            });
                        }
                    }
                }

                Loader {
                    active: connected.open && connected.entry !== undefined
                    visible: active
                    Layout.fillWidth: true
                    Layout.bottomMargin: Kirigami.Units.largeSpacing

                    sourceComponent: ToolServerDetails {
                        page: section.page
                        name: connected.modelData
                        entry: connected.entry
                    }
                }
            }
        }

        Flow {
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            ThemedControls.Button {
                text: Messages.i18n("Find installed tools…")
                icon.name: "edit-find"
                enabled: !section.scanning
                onClicked: section.scan()
            }

            ThemedControls.Button {
                text: Messages.i18n("Connect by hand…")
                icon.name: "list-add"
                checkable: true
                checked: section.addingByHand
                onToggled: section.addingByHand = checked
            }

            ThemedControls.BusyIndicator {
                running: section.scanning
                visible: running
                height: Kirigami.Units.iconSizes.smallMedium
                width: height
            }
        }

        QQC2.Label {
            Layout.fillWidth: true
            visible: !section.addingByHand && section.scanned && section.found.length === 0
            wrapMode: Text.Wrap
            opacity: 0.8
            text: Messages.i18n("Nothing more was found. Tools set up for other AI programs on this computer appear here.")
        }

        ColumnLayout {
            Layout.fillWidth: true
            visible: !section.addingByHand && section.found.length > 0
            spacing: Kirigami.Units.smallSpacing

            Repeater {
                model: section.found

                ColumnLayout {
                    id: candidate

                    required property var modelData

                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: Kirigami.Units.smallSpacing

                        Kirigami.Icon {
                            source: "plugins"
                            Layout.preferredWidth: Kirigami.Units.iconSizes.small
                            Layout.preferredHeight: Kirigami.Units.iconSizes.small
                        }

                        QQC2.Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            text: section.readable(candidate.modelData.name)
                        }

                        QQC2.Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            textFormat: Text.PlainText
                            text: candidate.modelData.source_path + "\n" + JSON.stringify([candidate.modelData.command, ...candidate.modelData.args])
                            font: Kirigami.Theme.smallFont
                            opacity: 0.6
                        }
                    }

                    Flow {
                        Layout.fillWidth: true
                        spacing: Kirigami.Units.smallSpacing

                        ThemedControls.Button {
                            text: Messages.i18n("Add")
                            icon.name: "list-add"
                            onClicked: section.adopt(candidate.modelData)
                        }
                    }


                }
            }
        }

        Loader {
            Layout.fillWidth: true
            active: section.addingByHand
            visible: active

            sourceComponent: AddToolServer {
                page: section.page
                onAdded: name => {
                    section.addingByHand = false;
                    section.page.report(Messages.i18n("Connected %1. Open its settings to add API keys or choose its tools.", section.readable(name)), false);
                }
            }
        }
    }
}
