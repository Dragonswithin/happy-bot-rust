// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

ConfigPage {
    id: page
    readonly property string cfg_daemonUrl: SharedUiPreferences.configuredUrl
    property string problem: ""

    Connections {
        target: SharedUiPreferences
        function onProblem(message) { page.problem = message; }
    }
    Component.onCompleted: {
        SharedUiPreferences.read();
    }

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing
        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: page.problem.length > 0
            text: page.problem
            type: Kirigami.MessageType.Error
        }
        ThemedControls.Button {
            visible: page.problem.length > 0 && !SharedUiPreferences.ui
            text: Messages.i18n("Try again")
            icon.name: "view-refresh"
            onClicked: {
                page.problem = "";
                SharedUiPreferences.read();
            }
        }
        EventSounds {
            Layout.fillWidth: true
            enabled: SharedUiPreferences.ui !== null
            choices: SharedUiPreferences.ui?.event_sounds ?? ({})
            onEdited: (event, fields) => SharedUiPreferences.save({event_sounds: { [event]: fields }})
            onPreviewRequested: (event, theme) => SharedUiPreferences.preview(event, theme)
        }
    }
}
