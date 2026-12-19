// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as Controls
import "messages.js" as Messages

FloatingButton {
    id: button
    objectName: "happyBotFloatingApp"
    property var controls: null
    session: AssistantSession {
        nudges: cue.nudgesEnabled ? cue.nudges : []
        onCapturingChanged: if (!capturing && helpDraft) button.refocus()
    }
    activity: ActivityMonitor { id: cue; session: button.session }
    posX: session.ui.floating_x ?? -1
    posY: session.ui.floating_y ?? -1
    idleOpacity: (session.ui.floating_opacity ?? 40) / 100
    busy: session.busy
    useRobotMascot: session.ui.robot_mascot !== false
    widthInGridUnits: session.ui.popup_width ?? 30
    heightInGridUnits: session.ui.popup_height ?? 26
    popupPosition: Qt.point(session.ui.floating_popup_x ?? -1, session.ui.floating_popup_y ?? -1)
    onPopupMoved: (x, y) => session.saveUi({floating_popup_x: x, floating_popup_y: y})
    onMoved: (x, y) => session.saveUi({floating_x: x, floating_y: y})
    onClicked: open()
    onCloseRequested: close()
    onMenuRequested: {
        if (menuByFinger) {
            open()
            Qt.callLater(() => touch.popup(button.contentItem))
        } else menu.popup(button.contentItem)
    }
    menuOpen: menu.visible || touch.visible
    // The open sound, as the original plays it whenever Happy Bot opens.
    onExpandedChanged: if (expanded && !activation.openingForVoice && !session.listening)
        session.request("POST", "/sound/play", { event: "open" }, () => {}, () => {})
    AppActivation {
        id: activation
        controls: button.controls
        page: button.page
        activity: cue
        expanded: button.expanded
        holdOpen: button.holdOpen
        onShowRequested: button.open()
        onHideRequested: button.close()
    }
    Connections {
        target: button.session.selectionFix
        function onReplaceStarted() { button.close() }
        function onReplaceFailed() { button.open() }
    }

    Controls.Action {
        id: configure
        text: Messages.i18n("Settings…")
        icon.name: "configure"
        onTriggered: { button.open(); button.page.settingsRequested() }
    }
    Controls.Action {
        id: wizard
        text: Messages.i18n("Setup wizard…")
        icon.name: "tools-wizard"
        onTriggered: { button.open(); button.openSetup() }
    }
    Controls.Action {
        id: newChat
        text: Messages.i18n("New conversation")
        icon.name: "document-new"
        onTriggered: {
            button.session.stopFinding()
            button.session.newChat()
            button.clearInput()
            button.open()
        }
    }
    Controls.Action {
        id: feedback
        property bool visible: true
        text: Messages.i18n("Send feedback…")
        icon.name: "tools-report-bug"
        onTriggered: button.page.activate({location: "https://github.com/Dragonswithin/happy-bot-kde/issues"})
    }
    component ButtonMenu: HappyBotMenu {
        parent: button.contentItem
        standalone: true
        configureAction: configure
        wizardAction: wizard
        newChatAction: newChat
        feedbackAction: feedback
        nativeLook: !button.useRobotMascot
        accent: button.shortcutAccent
        onTasksRequested: { button.open(); button.session.showTasks() }
        onQuitRequested: Qt.quit()
    }
    ButtonMenu { id: menu }
    ButtonMenu { id: touch; ownWindow: false }
}
