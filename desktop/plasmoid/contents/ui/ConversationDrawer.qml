/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3

/**
 * The conversations drawer: the saved chats and picture sessions (`chats`, the session's
 * `drawerChats` as ResultsView.qml passes them), newest first with pinned ones on top as the daemon
 * orders them, in a scrolling list under a "Conversations" heading. ResultsView.qml owns when it shows,
 * its width and its corner radius, and uses the animated reveal to resize the window and its drawer viewport together.
 *
 * A row's click opens a picture session in place (`session.showPictures`) or reports a chat with
 * `chatChosen(id)`, which ResultsView.qml answers by resuming it (`resumeChat`, draft included); a
 * chat other than the current one cannot be chosen while a reply is under way. Every saved row shows its pin
 * and delete buttons (no hover needed, so a finger reaches them; roadmap Phase 27): pin calls
 * `session.pinConversation`; delete first asks in the row (`confirming`, "Delete" or "Keep"), then calls
 * `session.deleteConversation`. While a phone is paired (`session.phonePaired`), the open chat's row also has a
 * phone button: it shows a picture code under the row (`carrying`, `session.carryToPhone`) with which the
 * phone opens the same chat. The highlighted row
 * is the open chat, or the open picture session while `picturesVisible`.
 *
 * It follows the window's look through `accent` and `nativeLook` (tool tips, highlight, tint).
 */
Rectangle {
    id: drawer
    objectName: "conversationDrawer"

    required property var session
    required property var popup  // the window's view, for dragging the window by the list (PopupScrollView.qml)
    property var chats: []
    property color accent: Kirigami.Theme.highlightColor
    property bool nativeLook: true
    property bool picturesVisible: false  // a picture session is open, so its row is the highlighted one
    property string carrying: ""  // the chat whose code for the phone is shown
    property var carried: null  // the daemon's `GET /phones/chat` for it, or {error}
    property string confirming: ""  // the row whose Delete was pressed, asking before it deletes
    property int inset: Kirigami.Units.largeSpacing
    property int gap: 0  // the window's colour left round the drawer
    // The header and the whole list, unscrolled: what the drawer would need to show every row.
    readonly property real naturalHeight: historyHeader.height + historyColumn.implicitHeight
    property bool open: true
    property real reveal: open ? 1 : 0
    onOpenChanged: if (!open) { confirming = ""; carrying = ""; }
    function carry(id) {
        carrying = carrying === id ? "" : id;
        carried = null;
        if (carrying) session.carryToPhone(id, data => { if (drawer.carrying === id) drawer.carried = data; });
    }

    signal chatChosen(string id)

    clip: true
    color: Qt.tint(Kirigami.Theme.backgroundColor, Qt.rgba(0, 0, 0, 0.12))
    gradient: Gradient {
        GradientStop { position: 0; color: Qt.darker(drawer.color, 1.22) }
        GradientStop { position: Math.min(1, Kirigami.Units.smallSpacing / Math.max(1, drawer.height)); color: drawer.color }
    }
    border.width: 1
    border.color: Qt.alpha(nativeLook ? Kirigami.Theme.textColor : accent, 0.32)
    Behavior on reveal {
        NumberAnimation {
            duration: Kirigami.Units.longDuration
            easing.type: Easing.InOutCubic
        }
    }
    enabled: open
    anchors.right: parent.right
    anchors.top: parent.top
    anchors.topMargin: drawer.gap
    anchors.bottom: parent.bottom
    anchors.bottomMargin: drawer.gap

    PlasmaComponents3.Label {
        id: historyHeader
        anchors.left: parent.left
        anchors.right: parent.right
        leftPadding: drawer.inset
        topPadding: drawer.inset
        bottomPadding: Kirigami.Units.smallSpacing
        text: drawer.chats.length ? Messages.i18n("Conversations") : Messages.i18n("No previous chats")
        font: Kirigami.Theme.smallFont
        opacity: 0.78
        elide: Text.ElideRight
    }

    PopupScrollView {
        popup: drawer.popup
        anchors.top: historyHeader.bottom
        anchors.bottom: parent.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.rightMargin: drawer.border.width
        anchors.bottomMargin: drawer.radius

        Flickable {

            // Flickable.acceptedButtons needs Qt 6.9. Older Qt (Debian 13) lacks it.
            Component.onCompleted: if ("acceptedButtons" in this) acceptedButtons = Qt.NoButton
            contentWidth: width
            contentHeight: historyColumn.implicitHeight
            clip: true

            Column {
                id: historyColumn

                width: parent.width
                topPadding: Kirigami.Units.smallSpacing
                bottomPadding: Kirigami.Units.smallSpacing

                Repeater {
                    model: drawer.chats

                    PlasmaComponents3.ItemDelegate {
                        id: saved
                        objectName: "conversation-" + modelData.id

                        required property var modelData

                        x: Kirigami.Units.smallSpacing
                        width: historyColumn.width - x * 2
                        padding: Kirigami.Units.largeSpacing
                        background: Rectangle {
                            radius: Kirigami.Units.cornerRadius * 2
                            color: saved.highlighted ? Qt.alpha(drawer.accent, 0.14)
                                : saved.hovered ? Qt.alpha(Kirigami.Theme.textColor, 0.07) : "transparent"
                            border.color: saved.visualFocus ? drawer.accent : "transparent"
                        }
                        // A picture session (Make a picture) opens there; a chat opens here.
                        readonly property bool pictures: modelData.kind === "pictures"
                        Accessible.name: pictures ? Messages.i18n("Pictures: %1", modelData.title) : Messages.i18n("Conversation: %1", modelData.title)
                        highlighted: pictures ? drawer.picturesVisible && modelData.id === drawer.session.pictureSession
                                              : !drawer.picturesVisible && modelData.id === drawer.session.conversationId
                        enabled: pictures || !drawer.session.busy || modelData.id === drawer.session.conversationId
                        onClicked: {
                            if (pictures) {
                                drawer.session.showPictures(modelData.id);  // the drawer stays as it is
                            } else {
                                drawer.chatChosen(modelData.id);
                            }
                        }
                        AssistantToolTip {
                            nativeLook: drawer.nativeLook
                            accent: drawer.accent
                            text: saved.modelData.title
                            visible: parent.hovered && titleLabel.truncated
                        }

                        contentItem: RowLayout {
                            spacing: Kirigami.Units.smallSpacing

                            Kirigami.Icon {
                                source: saved.pictures ? "draw-brush-symbolic" : "view-conversation-balloon-symbolic"
                                Layout.alignment: Qt.AlignTop
                                Layout.preferredWidth: Kirigami.Units.iconSizes.small
                                Layout.preferredHeight: Kirigami.Units.iconSizes.small
                                opacity: 0.65
                            }

                            ColumnLayout {
                                Layout.fillWidth: true
                                Layout.minimumWidth: 0
                                spacing: Kirigami.Units.smallSpacing / 2

                                PlasmaComponents3.Label {
                                    id: titleLabel
                                    Layout.fillWidth: true
                                    text: saved.modelData.title || Messages.i18n("Untitled")
                                    font.weight: saved.highlighted ? Font.DemiBold : Font.Normal
                                    elide: Text.ElideRight
                                    textFormat: Text.PlainText
                                }

                                PlasmaComponents3.Label {
                                    Layout.fillWidth: true
                                    text: drawer.session.busy && saved.highlighted ? Messages.i18n("Reply in progress")
                                        : drawer.session.chatDrafts[saved.modelData.id] ? Messages.i18n("Draft")
                                        : saved.modelData.updated ? Look.when(saved.modelData.updated) : ""
                                    elide: Text.ElideRight
                                    font: Kirigami.Theme.smallFont
                                    opacity: 0.6
                                }
                                PlasmaComponents3.Label {
                                    objectName: "conversationCarryText"
                                    visible: drawer.carrying === saved.modelData.id
                                    Layout.fillWidth: true
                                    wrapMode: Text.Wrap
                                    text: drawer.carried?.error ?? Messages.i18n("Scan this with Happy Bot on your phone to go on there.")
                                }
                                PhoneCode {
                                    objectName: "conversationCarryCode"
                                    visible: drawer.carrying === saved.modelData.id && rows.length > 0
                                    rows: drawer.carried?.qr ?? []
                                    side: Kirigami.Units.gridUnit * 9
                                    Accessible.name: Messages.i18n("Code that opens this chat on your phone")
                                }
                            }

                            ThemedControls.ToolButton {
                                objectName: "conversationCarry"
                                icon.name: "smartphone"
                                text: Messages.i18n("Continue on your phone")
                                display: QQC2.AbstractButton.IconOnly
                                visible: drawer.session.phonePaired === true && saved.highlighted && !saved.pictures
                                    && !!saved.modelData.updated && drawer.confirming !== saved.modelData.id
                                Layout.alignment: Qt.AlignTop
                                AssistantToolTip {
                                    nativeLook: drawer.nativeLook
                                    accent: drawer.accent
                                    text: parent.text
                                    visible: parent.hovered
                                }
                                onClicked: drawer.carry(saved.modelData.id)
                            }
                            ThemedControls.ToolButton {
                                icon.name: "pin"
                                text: saved.modelData.pinned ? Messages.i18n("Unpin") : Messages.i18n("Pin: keep it at the top and never expire it")
                                display: QQC2.AbstractButton.IconOnly
                                checkable: true
                                checked: saved.modelData.pinned === true
                                visible: !!saved.modelData.updated && drawer.confirming !== saved.modelData.id
                                AssistantToolTip {
                                    nativeLook: drawer.nativeLook
                                    accent: drawer.accent
                                    text: parent.text
                                    visible: parent.hovered
                                }
                                onToggled: drawer.session.pinConversation(saved.modelData.id, checked)
                            }

                            ThemedControls.ToolButton {
                                objectName: "conversationDelete"
                                icon.name: "edit-delete"
                                text: saved.pictures ? Messages.i18n("Delete these pictures") : Messages.i18n("Delete this conversation")
                                display: QQC2.AbstractButton.IconOnly
                                visible: !!saved.modelData.updated && drawer.confirming !== saved.modelData.id
                                AssistantToolTip {
                                    nativeLook: drawer.nativeLook
                                    accent: drawer.accent
                                    text: parent.text
                                    visible: parent.hovered
                                }
                                onClicked: drawer.confirming = saved.modelData.id
                            }
                            ThemedControls.Button {
                                objectName: "conversationDeleteYes"
                                visible: drawer.confirming === saved.modelData.id
                                icon.name: "edit-delete"
                                text: Messages.i18n("Delete")
                                onClicked: {
                                    drawer.confirming = "";
                                    drawer.session.deleteConversation(saved.modelData.id);
                                }
                            }
                            ThemedControls.Button {
                                objectName: "conversationDeleteNo"
                                visible: drawer.confirming === saved.modelData.id
                                text: Messages.i18n("Keep")
                                onClicked: drawer.confirming = ""
                            }
                        }
                    }
                }
            }
        }
    }
}
