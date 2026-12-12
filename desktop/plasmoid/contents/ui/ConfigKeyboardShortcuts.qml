// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

ConfigPage {
    id: page
    property string cfg_daemonUrl: SharedUiPreferences.configuredUrl
    property string problem: ""
    property string current: ""
    DaemonClient { id: client; configuredUrl: page.cfg_daemonUrl }
    function apply(value) {
        page.problem = ""
        client.request("POST", "/shortcuts", {shortcut: value}, data => {
            page.current = data.shortcut
        }, error => page.problem = error.error)
    }
    Component.onCompleted: client.request("GET", "/shortcuts", null, data => current = data.shortcut, () => {})
    Kirigami.FormLayout {
        readonly property var controlAppearance: SharedUiPreferences.ui
        RowLayout {
            Kirigami.FormData.label: qsTr("Open Happy Bot:")
            Layout.fillWidth: true
            ThemedControls.TextField {
                id: shortcut
                text: page.current
                placeholderText: qsTr("Shortcut")
                Layout.fillWidth: true
                onAccepted: page.apply(text)
            }
            ThemedControls.Button {
                text: qsTr("Apply")
                enabled: shortcut.text !== page.current
                onClicked: page.apply(shortcut.text)
            }
        }
        Flow {
            objectName: "readyShortcuts"
            Kirigami.FormData.label: qsTr("Or choose:")
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing
            Repeater {
                model: ["Meta+H", "Meta+Shift+Space", "Ctrl+Alt+H"]
                ThemedControls.Button {
                    required property string modelData
                    text: modelData
                    onClicked: page.apply(modelData)
                }
            }
        }
        ThemedControls.Button {
            objectName: "rewriteShortcut"
            Kirigami.FormData.label: qsTr("Rewrite selected text:")
            text: qsTr("Change shortcut…")
            Accessible.name: qsTr("Change the Rewrite selected text shortcut")
            icon.name: "input-keyboard-symbolic"
            onClicked: client.request("POST", "/shortcuts", {configure: true}, () => page.problem = "",
                                     error => page.problem = error.error)
        }
        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: !!page.problem
            type: Kirigami.MessageType.Error
            text: page.problem
        }
    }
}
