// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami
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
    onClicked: openForApplication()
    /** Open noting the application the user is in (the original's openForApplication). */
    function openForApplication() {
        session.captureApplication()
        // AssistantPage prepares and refreshes itself when it becomes shown.
        // Only a second activation of an already open window needs a refresh here.
        if (expanded) {
            session.refreshHistory()
            session.refreshStatus()
        } else {
            open()
        }
    }
    onCloseRequested: close()
    onMenuRequested: {
        if (menuByFinger) {
            open()
            touchMenuDelay.restart()
        } else menu.popup(button.contentItem)
    }
    menuOpen: menu.visible || touch.visible
    // A held finger's menu waits for the window to open, then shows centred near its top, as the original.
    Timer {
        id: touchMenuDelay
        interval: Kirigami.Units.longDuration + 100
        onTriggered: {
            const host = button.contentItem
            touch.popup(host, Math.max(0, (host.width - touch.implicitWidth) / 2), Kirigami.Units.gridUnit * 3)
        }
    }
    // The open sound, as the original plays it whenever Happy Bot opens.
    onExpandedChanged: {
        if (expanded && !activation.openingForVoice && !session.listening)
            session.request("POST", "/sound/play", { event: "open" }, () => {}, () => {})
        // Closing Happy Bot while it listens drops the recording, as the original does.
        if (!expanded && session.listening) session.stopListening(true)
    }
    AppActivation {
        id: activation
        controls: button.controls
        page: button.page
        activity: cue
        expanded: button.expanded
        holdOpen: button.holdOpen
        onShowRequested: action => {
            // Settings opens its own window; the floating view stays as it is, as in the original.
            if (action === "settings") return
            if (action.startsWith("setup")) button.open()
            else button.openForApplication()
        }
        onHideRequested: button.close()
        onNewChatRequested: newChat.trigger()
        onFeedbackRequested: feedback.trigger()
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
            button.openForApplication()
        }
    }
    Controls.Action {
        id: feedback
        property bool visible: true
        text: Messages.i18n("Send feedback…")
        icon.name: "tools-report-bug"
        onTriggered: button.page.activate({location: "https://github.com/Dragonswithin/happy-bot-rust/issues"})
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
