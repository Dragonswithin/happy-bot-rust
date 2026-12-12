/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * The popup's per-chat AI picker, a small drop-down shown in ResultsView.qml
 * beside the typing field in both assistant windows. It is shown only when two or more AIs are set up.
 *
 * "Automatic" leaves the chat on the user's order of AIs ("Your models" on
 * the setup wizard's Chat step); choosing one AI sends every request of this chat to that AI alone.
 * The choice lives in `session.chatModel` (AssistantSession.qml), which sends
 * it with each request and restores it when a saved chat is reopened; this
 * component only shows and changes it. Online AIs are marked "online" and
 * the user's own servers "your server" (setup's "Use my own server", which
 * count as private), so the user sees where their words would go.
 */
AssistantComboBox {
    id: picker
    objectName: "chatModelPicker"
    required property var session
    readonly property var names: [""].concat(session.models.map(item => item.name))

    visible: session.models.length > 1
    enabled: !session.busy
    Layout.preferredWidth: Kirigami.Units.gridUnit * 7.5
    model: [Messages.i18n("Automatic")].concat(session.models.map(item => item.online ? Messages.i18n("%1 (online)", item.name)
        : item.own_server ? Messages.i18n("%1 (your server)", item.name) : item.name))
    currentIndex: Math.max(0, names.indexOf(session.chatModel))
    onActivated: index => session.chatModel = names[index]
    Accessible.name: Messages.i18n("AI for this chat")
    AssistantToolTip {
        nativeLook: picker.nativeLook
        accent: picker.accent
        text: session.chatModel === ""
            ? Messages.i18n("Automatic selection uses the order set in the setup wizard's Chat step and the capabilities this request needs")
            : Messages.i18n("This chat uses %1 only", session.chatModel)
        visible: picker.hovered && !picker.popup.visible
    }
}
