/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2

import org.kde.kirigami as Kirigami
import org.kde.plasma.extras as PlasmaExtras

/**
 * Happy Bot's "Ask or search anything" field (ResultsView.qml's `field`): Plasma's search field drawn
 * in the window's look (`accent`, `nativeLook`), with its buttons inside it on the side text runs
 * towards (`fieldButtons`, mirrored for right-to-left text): Attach files (shown while `attachShown`,
 * the conversation; `attachRequested`), Send (or "Open selected result" while `resultSelected`;
 * `sendRequested`, offered only with text and no help request pending) and, when the session has voice
 * (`session.voiceEnabled`), the microphone, drawn as full-colour artwork rather than Plasma's monochrome
 * action icon (`talkRequested`, to start or stop listening). The field is tall enough for each button to be
 * a fingertip square (Look.qml `touchTarget`); its owner keeps it at least `minimumWidth` wide.
 *
 * It only reports these presses. What the text means, its placeholder, and what Enter, the arrows,
 * Tab, the Menu key and Escape do belong to ResultsView.qml, which sets them on its instance.
 */
PlasmaExtras.SearchField {
    id: root
    // The default limit is 32,767 UTF-16 units. Keep pasted drafts intact,
    // including up to 20,000 supplementary characters, for validation.
    maximumLength: 2147483647
    // Its buttons sit `buttonInset` inside the border, clear of its rounded outline, and the field is tall enough
    // for them to stay a fingertip (Look.touchTarget) there.
    readonly property int buttonInset: Math.max(2, Math.round(Kirigami.Units.smallSpacing * 0.75))
    implicitHeight: Math.max(Look.touchTarget + 2 * buttonInset, implicitBackgroundHeight + topInset + bottomInset,
                             contentHeight + topPadding + bottomPadding)

    required property var session
    property color accent: Kirigami.Theme.highlightColor
    property bool nativeLook: true
    property bool attachShown: false
    property bool resultSelected: false
    // The narrowest the field may be: its buttons and a few words of text beside them. A row that squeezed it
    // further let the fingertip-sized buttons spill out of the box (the maintainer, 2026-12-01).
    readonly property real minimumWidth: fieldButtons.width + Kirigami.Units.gridUnit * 5

    signal attachRequested()
    signal sendRequested()
    signal talkRequested()

    background: Rectangle {
        readonly property bool buttonsOnLeft: root.effectiveHorizontalAlignment === TextInput.AlignRight
        readonly property var margins: ({
            left: Kirigami.Units.smallSpacing + (buttonsOnLeft ? fieldButtons.width + root.buttonInset : 0),
            right: Kirigami.Units.smallSpacing + (buttonsOnLeft ? 0 : fieldButtons.width + root.buttonInset),
            top: 0, bottom: 0
        })
        color: Kirigami.Theme.backgroundColor
        radius: Kirigami.Units.cornerRadius * 2
        border.color: root.activeFocus ? root.accent : Qt.alpha(Kirigami.Theme.textColor, 0.25)
    }
    rightActions: []
    // Draw the microphone as full-colour artwork in the field. Plasma's
    // action delegate can render a themed, monochrome microphone.
    Row {
        id: fieldButtons
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.margins: root.buttonInset
        spacing: Kirigami.Units.smallSpacing
        LayoutMirroring.enabled: root.effectiveHorizontalAlignment === TextInput.AlignRight

        component FieldButton: ThemedControls.ToolButton {
            height: fieldButtons.height
            width: implicitHeight
            focusPolicy: Qt.TabFocus
            AssistantToolTip {
                nativeLook: root.nativeLook
                accent: root.accent
                text: parent.text
                visible: parent.hovered || parent.activeFocus
            }
        }
        FieldButton {
            visible: root.attachShown
            enabled: !root.session.busy && !root.session.checkingFiles
            icon.name: "mail-attachment"
            objectName: "attachFiles"
            text: Messages.i18n("Attach files")
            display: QQC2.AbstractButton.IconOnly
            onClicked: root.attachRequested()
        }
        FieldButton {
            display: QQC2.AbstractButton.IconOnly
            icon.name: root.resultSelected ? "go-next" : "document-send-symbolic"
            text: root.resultSelected ? Messages.i18n("Open selected result") : Messages.i18n("Send request")
            enabled: root.text.trim().length > 0 && !root.session.helpPending
            onClicked: root.sendRequested()
        }
        FieldButton {
            visible: root.session.voiceEnabled
            enabled: !root.session.helpPending
            text: root.session.listening ? Messages.i18n("Stop listening") : Messages.i18n("Talk to Happy Bot")
            Accessible.name: text
            Accessible.checkable: true
            Accessible.checked: root.session.listening
            onClicked: root.talkRequested()
            contentItem: Item {
                implicitWidth: Kirigami.Units.iconSizes.smallMedium  // as big as its neighbours' icons
                implicitHeight: implicitWidth
                MicrophoneIcon {
                    anchors.centerIn: parent
                    width: parent.implicitWidth
                    height: width
                    accent: root.accent
                    nativeLook: root.nativeLook
                    recording: root.session.listening
                }
            }
        }
    }
}
