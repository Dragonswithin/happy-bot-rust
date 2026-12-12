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
 * Skynet mode on the Advanced page (ConfigAdvanced.qml): the daemon's
 * `skynet_mode` setting, under which every action in the user's own chats
 * runs without asking and no approval card appears (src/happy_bot/permissions.py
 * `effective_policy`). The approval choice on the Behaviour page
 * (SetupBehavior.qml) is kept and applies again once it is off.
 *
 * Turning it on takes two steps: the switch reveals a warning with "Turn on
 * Skynet mode" and "Cancel", so a stray click cannot do it. Turning it off
 * is immediate. While it is on, the chat window shows SkynetBanner.qml.
 */
SettingsSection {
    id: section

    required property var page
    readonly property bool on: page.settings?.skynet_mode === true
    property bool confirming: false

    function save(value) {
        section.confirming = false;
        section.page.save(function(settings) { settings.skynet_mode = value; });
    }

    appearance: page.settings?.ui
    Layout.fillWidth: true
    title: Messages.i18n("Skynet mode")
    iconName: "security-low"
    description: Messages.i18n("Happy Bot carries out every action without asking first, including deleting files, installing software and changing the system. No approval cards appear.")
    headerArtwork: Component {
        SkynetEmblem { objectName: "skynetSettingsEmblem" }
    }

    ThemedControls.Switch {
        id: toggle
        objectName: "skynetSwitch"
        text: Messages.i18n("Run every action without asking")
        checked: section.on || section.confirming
        onToggled: {
            if (checked && !section.on) {
                section.confirming = true;
            } else if (!checked) {
                if (section.on) section.save(false);
                section.confirming = false;
            }
        }
    }

    ColumnLayout {
        objectName: "skynetConfirm"
        visible: section.confirming
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing

        QQC2.Label {
            Layout.fillWidth: true
            text: Messages.i18n("A misunderstood request can delete files or break the system, and nothing will stop to ask you. Every action is still listed in the chat and can be undone where Happy Bot can undo it.")
            wrapMode: Text.Wrap
            color: Kirigami.Theme.negativeTextColor
        }
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            ThemedControls.Button {
                objectName: "skynetConfirmOn"
                text: Messages.i18n("Turn on Skynet mode")
                icon.name: "dialog-warning"
                onClicked: section.save(true)
            }
            ThemedControls.Button {
                objectName: "skynetConfirmCancel"
                text: Messages.i18n("Cancel")
                onClicked: section.confirming = false
            }
        }
    }
}
