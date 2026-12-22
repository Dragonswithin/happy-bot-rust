// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "messages.js" as Messages
import "HappyBot/Bridge" as Bridge

/**
 * Keyboard shortcuts on Windows: the one that opens the search bar.
 *
 * Plasma keeps the shortcut on Linux (ui/ConfigKeyboardShortcuts.qml). Here it
 * is the setting `ui.search_shortcut`, which the app registers with Windows
 * (SearchBar.qml). A new one is recorded by pressing it, and saved only if no
 * other program has it. An empty setting turns the shortcut off.
 */
ConfigPage {
    id: page

    property string cfg_daemonUrl: SharedUiPreferences.configuredUrl
    readonly property string preset: "Ctrl+Alt+Space"
    readonly property string current: SharedUiPreferences.ui?.search_shortcut ?? preset
    property string problem: ""

    onCurrentChanged: problem = current ? recorder.check(current) : ""
    Component.onCompleted: currentChanged()

    function apply(value) {
        record.checked = false;
        problem = value ? recorder.check(value) : "";
        if (!problem && value !== current) SharedUiPreferences.save({search_shortcut: value});
    }

    Bridge.GlobalShortcut { id: recorder }
    Connections {
        target: SharedUiPreferences
        function onProblem(message) { if (message) page.problem = message; }
    }

    Kirigami.FormLayout {
        readonly property var controlAppearance: SharedUiPreferences.ui

        RowLayout {
            Kirigami.FormData.label: Messages.i18n("Open the search bar:")
            ThemedControls.Button {
                id: record
                objectName: "searchShortcutButton"
                checkable: true
                icon.name: "input-keyboard-symbolic"
                text: checked ? Messages.i18n("Press the new shortcut…") : page.current || Messages.i18n("None")
                Accessible.name: Messages.i18n("Shortcut for the search bar: %1", text)
                onActiveFocusChanged: if (!activeFocus) checked = false
                // Recording takes every key, also Space and Tab. Escape alone ends it.
                Keys.onShortcutOverride: event => event.accepted = checked
                Keys.onPressed: event => {
                    if (!checked) return;
                    event.accepted = true;
                    if (event.key === Qt.Key_Escape && event.modifiers === Qt.NoModifier) {
                        checked = false;
                        return;
                    }
                    const pressed = recorder.written(event.key, event.modifiers);
                    if (pressed) page.apply(pressed);
                }
            }
            ThemedControls.Button {
                objectName: "searchShortcutReset"
                text: Messages.i18n("Use %1", page.preset)
                visible: page.current !== page.preset
                onClicked: page.apply(page.preset)
            }
            ThemedControls.Button {
                objectName: "searchShortcutOff"
                text: Messages.i18n("Turn off")
                visible: page.current.length > 0
                onClicked: page.apply("")
            }
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("The shortcut works in every program. The icon beside the clock and the floating button open Happy Bot too.")
        }
        Kirigami.InlineMessage {
            objectName: "searchShortcutProblem"
            Layout.fillWidth: true
            visible: page.problem.length > 0
            type: Kirigami.MessageType.Error
            text: page.problem
        }
    }
}
