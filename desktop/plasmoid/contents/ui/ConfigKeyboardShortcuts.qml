// SPDX-License-Identifier: MIT
// Keyboard shortcuts as the original draws them: KDE's KeySequenceItem for
// "Open Happy Bot", ready-made choices and a link to System Settings for
// "Rewrite selected text". The original stored the panel widget's own global
// shortcut; the Rust app is not a widget, so every change goes to the
// session daemon (`/shortcuts`), which registers it with KGlobalAccel. The
// portable build uses desktop/portable/ConfigKeyboardShortcuts.qml.
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.kquickcontrols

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
            hotkey.keySequence = page.current
        }, error => {
            page.problem = error.error
            hotkey.keySequence = page.current
        })
    }
    Component.onCompleted: client.request("GET", "/shortcuts", null, data => {
        page.current = data.shortcut
        hotkey.keySequence = page.current
    }, () => {})

    Kirigami.FormLayout {
        readonly property var controlAppearance: SharedUiPreferences.ui

        KeySequenceItem {
            id: hotkey
            objectName: "openShortcut"
            Kirigami.FormData.label: Messages.i18n("Open Happy Bot:")
            ThemedControls.EmbeddedButtons { host: hotkey }
            patterns: ShortcutPattern.Modifier | ShortcutPattern.ModifierAndKey
            onKeySequenceModified: if (String(keySequence) !== page.current) page.apply(String(keySequence))
        }
        Flow {
            id: readyShortcuts
            objectName: "readyShortcuts"
            Kirigami.FormData.label: Messages.i18n("Or choose:")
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
            Kirigami.FormData.label: Messages.i18n("Rewrite selected text:")
            text: Messages.i18n("Change shortcut…")
            Accessible.name: Messages.i18n("Change the Rewrite selected text shortcut")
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
