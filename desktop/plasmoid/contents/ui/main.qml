// SPDX-License-Identifier: MIT
// Plasma supplies the inline field and window geometry. The panel, popup
// and standalone app share the Rust session protocol and selection policy.
pragma ComponentBehavior: Bound
import QtQuick
import org.kde.kirigami as Kirigami
import org.kde.plasma.core as PlasmaCore
import org.kde.plasma.plasmoid
import "messages.js" as Messages
import "barInput.js" as BarInput
import "HappyBot/Bridge" as Bridge

PlasmoidItem {
    id: root
    readonly property bool supported: Qt.platform.pluginName.startsWith("wayland")
    readonly property bool barMode: supported && Plasmoid.configuration.inputInPanel
        && Plasmoid.formFactor !== PlasmaCore.Types.Vertical
    readonly property alias session: session
    readonly property alias resultsDialog: results
    readonly property alias homePopup: popup
    readonly property bool animatePanelMascot: session.ui.robot_mascot && session.ui.mascot_animations !== false
    readonly property string robotStyle: session.ui.robot_style ?? "pip"
    readonly property var controlAppearance: session.ui
    readonly property color assistantAccent: Look.assistantAccent(session.ui.robot_mascot, robotStyle, Kirigami.Theme.highlightColor)
    readonly property string feedbackUrl: Plasmoid.metaData.bugReportUrl || ""
    readonly property string barText: barMode && fullRepresentationItem ? fullRepresentationItem.text.trim() : ""
    property bool wantsInput: false
    property bool barFocused: false
    // Plasma changes the panel's keyboard interactivity with its status.
    // With the pointer still and animation off there may be no next frame.
    readonly property Bridge.Presentation panelSurface: Bridge.Presentation {}
    onWantsInputChanged: Qt.callLater(function() {
        root.panelSurface.commitLayer(root.Window.window)
    })
    readonly property Bridge.UpdateGuard barGuard: Bridge.UpdateGuard {
        needed: root.wantsInput || root.barFocused || root.barText.length > 0
    }

    // As the original: the mascot's current pose (images/tray, desktop/tray-poses.py), or without the
    // mascot the microphone while recording.
    Plasmoid.icon: session.ui.robot_mascot && iconActivity.trayPose
        ? Qt.resolvedUrl("../images/tray/" + Look.robotDesign(root.robotStyle).id + "-" + iconActivity.trayPose + ".svg").toString()
        : iconActivity.recording && !session.ui.robot_mascot ? Look.activeMicrophoneIcon.toString()
        : Look.assistantIcon(session.ui.robot_mascot, root.robotStyle)
    Plasmoid.title: qsTr("Happy Bot")
    // Passive while idle, so Plasma can tuck the widget into the system tray, as the original does.
    Plasmoid.status: !supported ? PlasmaCore.Types.HiddenStatus
        : wantsInput ? PlasmaCore.Types.AcceptingInputStatus
        : session.pendingApprovals > 0 ? PlasmaCore.Types.NeedsAttentionStatus
        : iconActivity.recording || session.busy || popup.visible ? PlasmaCore.Types.ActiveStatus
        : PlasmaCore.Types.PassiveStatus
    toolTipSubText: iconActivity.description() || session.statusText
    activationTogglesExpanded: false
    preferredRepresentation: barMode ? fullRepresentation : compactRepresentation

    onBarModeChanged: if (root.wantsInput) root.dismissBar()
    AssistantSession {
        id: session
        configuredUrl: Plasmoid.configuration.daemonUrl || ""
        nudges: iconActivity.nudgesEnabled ? iconActivity.nudges : []
        onCapturingChanged: if (!capturing && helpDraft) popup.refocus()
    }
    ActivityMonitor {
        id: iconActivity
        session: root.session
        onCleared: if (root.barFocused && !root.barText) root.session.showRecent()
    }
    SearchSelection {
        id: selection
        session: root.session
        query: root.barText
        active: root.barMode && root.barFocused && !popup.visible
        recentOnEmpty: true
        onActivate: hit => root.openBarHit(hit)
        onAsk: text => root.askFromBar(text)
        onRecall: delta => {
            const page = popup.page
            if (!page.sent.length) return
            page.recall = Math.max(0, Math.min(page.sent.length, page.recall + delta))
            root.setBar(page.sent[page.recall] || "")
        }
    }
    PanelPressObserver {
        parent: (Plasmoid.formFactor === PlasmaCore.Types.Horizontal
                                    || Plasmoid.formFactor === PlasmaCore.Types.Vertical)
            ? root.Window.window?.contentItem ?? null : null
        enabled: parent !== null
        applet: root.barMode ? root.fullRepresentationItem : root.compactRepresentationItem
        onOutsidePressed: {
            const hiddenAt = popup.hiddenAt;
            const dismiss = popup.visible;
            // Let Plasma finish delivering the press before changing the layer surface.
            Qt.callLater(() => {
                if (dismiss && popup.visible && popup.hiddenAt === hiddenAt && !popup.holdOpen)
                    popup.visible = false;
                session.request("POST", "/app/panel-press", {}, () => {}, () => {});
            });
        }
    }


    // The open sound, as the original plays it whenever the assistant opens
    // (not when it opens to listen).
    readonly property bool assistantOpen: popup.visible
    onAssistantOpenChanged: if (assistantOpen && !session.listening)
        session.request("POST", "/sound/play", { event: "open" }, () => {}, () => {})
    ResultsPopup {
        id: popup
        objectName: "homePopup"
        session: root.session
        location: Plasmoid.location
        anchorItem: root
        onCloseRequested: root.closePopup()
        onDismissed: if (session.listening) session.stopListening(true)
    }
    compactRepresentation: CompactRepresentation {
        id: compactIcon
        accent: root.assistantAccent
        status: session.status
        iconName: Plasmoid.icon
        activity: iconActivity
        robotStyle: root.robotStyle
        animateMascot: root.animatePanelMascot
        busy: session.busy
        needsAttention: session.pendingApprovals > 0
        Accessible.description: iconActivity.description()
        open: popup.visible
        onClicked: {
            session.captureApplication();  // the application the user was in, as from the floating button
            popup.fingerInput = compactIcon.pressedByFinger;  // a finger: no on-screen keyboard until the field is tapped
            root.togglePopup();
        }
        onMenuRequested: compactIcon.pressedByFinger ? root.showPanelTouchMenu() : contextMenu.popup(compactIcon)
    }

    fullRepresentation: PanelBar {
        id: panelBar
        enabled: !root.barGuard.blocked
        nativeLook: !session.ui.robot_mascot
        accent: root.assistantAccent
        robotStyle: root.robotStyle
        iconDescription: iconActivity.description()
        busy: session.busy
        statusText: session.pendingApprovals > 0 ? Messages.i18n("Waiting for your approval — open Happy Bot")
            : session.needsSetup && session.status !== "offline" ? Messages.i18n("Type here, or press Enter to set up")
            : session.statusText
        offline: session.status === "offline" || session.pendingApprovals > 0 || session.needsSetup
        iconName: Plasmoid.icon
        activity: iconActivity
        animateMascot: root.animatePanelMascot
        widthInGridUnits: Plasmoid.configuration.barWidth

        onFocusRequested: {
            session.captureApplication();
            if (session.pendingApprovals > 0) {
                root.openPopup();
            } else {
                root.focusBar();
            }
        }
        voiceEnabled: session.voiceEnabled
        listening: session.listening
        voiceProblem: session.voiceProblem
        onMicClicked: session.talk(text => root.askFromBar(text), () => root.focusBar())
        onAccepted: text => {
            if (!text && selection.index < 0) {
                if (session.needsSetup) root.openSettings()
                else root.openPopup()
            }
            else if (!selection.explicitAsk && BarInput.isWebAddress(text)) {
                root.dismissBar()
                root.openPopup()
                popup.page.parkChat()
                popup.page.openWeb(text)
            } else if (!popup.page.opening) selection.accept(text)
        }
        onActionsRequested: results.openSelectedMenu()
        onCompleteRequested: {
            const hit = session.hits[Math.max(0, selection.index)]
            if (hit) root.setBar(hit.title)
        }
        onTextEdited: text => {
            if (session.finding || session.reader.article) session.stopFinding()
            selection.edited(text)
        }
        onSelectionMove: delta => selection.move(delta)
        onDismissed: root.closePopup()
        onMenuRequested: panelBar.menuByFinger ? root.showPanelTouchMenu() : contextMenu.popup(panelBar)
        onIconClicked: {
            session.captureApplication();
            root.togglePopup();
        }
        onInputFocusedChanged: {
            if (inputFocused) {
                barBlur.stop();
                root.barFocused = true;
                if (root.barText.length === 0 && !session.showingRecent) {
                    session.showRecent();
                }
            } else {
                root.wantsInput = false;
                barBlur.restart();
            }
        }
    }


    Timer {
        id: barBlur
        interval: 300
        // Listening for the bar keeps it, as the original does.
        onTriggered: if (!popup.visible && !popup.page.opening && !session.listening) root.dismissBar()
    }
    PanelResults {
        id: results
        session: session
        visualParent: root.fullRepresentationItem
        location: Plasmoid.location
        visible: root.barMode && root.barFocused && !popup.visible
            && (root.barText.length > 0 ? session.searching || session.searchedText.length > 0
                                        : session.showingRecent && session.hits.length > 0)
        minimumWidthInGridUnits: session.ui.popup_width
        maximumHeightInGridUnits: session.ui.popup_height
        query: root.barText
        selectedIndex: selection.index
        explicitAsk: selection.explicitAsk
        assistantIcon: Look.assistantIcon(session.ui.robot_mascot, root.robotStyle)
        useRobotMascot: session.ui.robot_mascot
        onResultActivated: hit => root.openBarHit(hit)
        onFileActionRequested: (hit, action) => {
            if (action === "ask") {
                root.dismissBar()
                root.openPopup()
            }
            popup.page.fileActionRequested(hit, action)
        }
        onAskRequested: text => root.askFromBar(text)
    }

    // Plasma exports these actions to the system tray when running standalone.
    // The shortcut menus use the same actions so labels and behavior stay in sync.
    Plasmoid.contextualActions: [
        PlasmaCore.Action {
            id: configureHappyBot
            // "Settings…", not "Configure…": setting features up is the wizard's job (the next action);
            // Settings holds the app's preferences.
            text: Messages.i18n("Settings…")
            icon.name: "configure"
            onTriggered: root.openSettings()
        },
        PlasmaCore.Action {
            id: setupWizard
            text: Messages.i18n("Setup wizard…")
            icon.name: "tools-wizard"
            onTriggered: root.openSetup()
        },
        PlasmaCore.Action {
            id: newConversation
            text: Messages.i18n("New conversation")
            icon.name: "document-new"
            onTriggered: {
                session.stopFinding();
                session.newChat();
                root.dismissBar();
                root.openForApplication();
                popup.page.clearInput();
            }
        },
        PlasmaCore.Action {
            id: sendFeedback
            text: Messages.i18n("Send feedback…")
            icon.name: "tools-report-bug"
            visible: root.feedbackUrl.length > 0
            onTriggered: popup.page.activate({location: root.feedbackUrl})
        }
    ]

    // The right-click menus (HappyBotMenu.qml): the panel icon's and bar's, and the floating button's,
    // which has no "Remove from panel" (it is not in a panel) and whose Quit ends the app.
    HappyBotMenu {
        id: contextMenu
        nativeLook: !session.ui.robot_mascot
        accent: root.assistantAccent
        configureAction: configureHappyBot
        wizardAction: setupWizard
        newChatAction: newConversation
        feedbackAction: sendFeedback
        onTasksRequested: root.openTasks()
        onRemoveRequested: Plasmoid.internalAction("remove").trigger()
    }
    HappyBotMenu {
        id: panelTouchMenu
        objectName: "panelTouchMenu"
        ownWindow: false
        parent: popup.contentItem
        nativeLook: !session.ui.robot_mascot
        accent: root.assistantAccent
        configureAction: configureHappyBot
        wizardAction: setupWizard
        newChatAction: newConversation
        feedbackAction: sendFeedback
        onTasksRequested: root.openTasks()
        onRemoveRequested: Plasmoid.internalAction("remove").trigger()
    }
    function showPanelTouchMenu() {
        popup.fingerInput = true;
        root.openPopup();
        panelTouchMenuDelay.restart();
    }
    Timer {
        id: panelTouchMenuDelay
        interval: Kirigami.Units.longDuration + 100  // the popup has opened
        onTriggered: {
            const host = panelTouchMenu.parent;
            if (host)
                panelTouchMenu.popup(host, Math.max(0, (host.width - panelTouchMenu.implicitWidth) / 2),
                                     Kirigami.Units.gridUnit * 3);
        }
    }

    function dismissBar() {
        barBlur.stop()
        wantsInput = false
        barFocused = false
        selection.reset()
        if (barMode && fullRepresentationItem) {
            fullRepresentationItem.setText("")
            fullRepresentationItem.releaseFocus()
        }
        if (!popup.visible) session.clearSearch()
    }
    function setBar(text) {
        if (!barMode || !fullRepresentationItem) return
        fullRepresentationItem.setText(text)
        selection.edited(text)
    }
    function focusBar() {
        if (popup.visible) closePopup()
        if (!barMode) return
        wantsInput = true
        barBlur.stop()
        Qt.callLater(() => {
            if (root.wantsInput && root.barMode && root.fullRepresentationItem)
                root.fullRepresentationItem.takeFocus()
        })
    }
    function togglePopup() {
        if (popup.visible || Date.now() - popup.hiddenAt < 250) closePopup()
        else openPopup()
    }
    function openPopup() {
        if (!supported) return
        if (popup.visible) { popup.refocus(); return }
        const draft = barText
        dismissBar()
        popup.visible = true
        if (draft) {
            popup.page.parkChat()
            session.startFinding("files")
            popup.page.setInput(draft)
        }
    }
    /** Open the popup noting the application the user is in (the original's openForApplication). */
    function openForApplication() {
        session.captureApplication()
        if (!popup.visible) openPopup()
    }
    function closePopup() {
        if (popup.visible) popup.page.closingPopup()
        popup.visible = false
        dismissBar()
    }
    function openTasks() {
        openPopup()
        popup.page.parkChat()
        session.showTasks()
    }
    function openSetup() {
        openPopup()
        popup.page.openSetup()
    }
    /** Happy Bot's settings belong to the app, as in the original: start it if needed and open them there. */
    function openSettings() {
        closePopup()
        session.request("POST", "/app", { start: true }, () => {
            session.request("POST", "/app/show", { action: "settings" }, () => {}, () => {})
        }, () => {})
    }
    function askFromBar(text) {
        if (!text) return
        dismissBar()
        openPopup()
        popup.page.parkChat()
        if (session.busy) popup.page.setInput(text)
        else popup.page.ask(text)
    }
    function openBarHit(hit) {
        if (hit.action?.type === "conversation" || hit.source === "library") {
            dismissBar()
            openPopup()
        }
        popup.page.activate(hit)
        if (hit.action?.type === "character" || hit.action?.type === "copy") dismissBar()
    }
    Connections {
        target: popup.page
        function onActivatedResult() { root.dismissBar() }
        // Nothing in the bar's list shows a failure, so the popup shows it, as the original does.
        function onActivationFailed(message) {
            if (popup.visible) return
            root.dismissBar()
            root.openPopup()
            session.appendEntry("error", message)
        }
    }
    Connections {
        target: Plasmoid
        // The hotkey (the widget's global shortcut): Happy Bot for the application in use, in the
        // popup in either form, as the original does.
        function onActivated() {
            if (popup.visible || Date.now() - popup.hiddenAt < 300) root.closePopup()
            else root.openForApplication()
        }
    }
    Connections {
        target: session.selectionFix
        function onReplaceStarted() { root.closePopup() }
        function onReplaceFailed() { root.openPopup() }
    }
}
