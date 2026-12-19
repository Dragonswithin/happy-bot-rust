// SPDX-License-Identifier: MIT
// One activation stream per app process. A restarted daemon may reset both
// counters. An old request must never reopen a recording or a private chat.
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages

Item {
    id: listener
    required property var controls
    required property var page
    required property var activity
    required property bool expanded
    required property bool holdOpen
    readonly property var session: page.session
    property int count: -1
    property int presses: -1
    property bool started: false
    // True while the "Talk to Happy Bot" action opens the window: it then
    // listens instead of playing the open sound (the original's openingForVoice).
    property bool openingForVoice: false
    // The tray shows the mascot's current pose (images/tray, desktop/tray-poses.py), or without the
    // mascot the microphone while recording, as the original's tray icon did.
    readonly property string trayImage: session.ui.robot_mascot !== false
        ? Qt.resolvedUrl("../images/tray/" + Look.robotDesign(session.ui.robot_style ?? "pip").id
                         + (activity.trayPose ? "-" + activity.trayPose : "") + ".svg").toString()
        : activity.recording ? Look.activeMicrophoneIcon.toString() : Look.assistantIcon(false, "")
    readonly property string tooltip: activity.description()
        ? Messages.i18n("Happy Bot: %1", activity.description()) : Messages.i18n("Happy Bot")
    visible: false
    /** `action` is what the window opens for ("open", "settings", "setup", "talk", "fix", "chat:<id>"). */
    signal showRequested(string action)
    signal hideRequested()
    signal newChatRequested()
    signal feedbackRequested()
    function activate(action, first) {
        if (!action || action === "start") return
        if (action === "new") { newChatRequested(); return }
        if (action === "feedback") { feedbackRequested(); return }
        if (action === "open" && expanded && !first && !holdOpen) { hideRequested(); return }
        openingForVoice = action === "talk" && !session.listening
        showRequested(action)
        openingForVoice = false
        Qt.callLater(() => {
            if (action === "settings") page.settingsRequested()
            else if (action === "setup" || action.startsWith("setup:")) page.openSetup(action.slice(6))
            else if (action.startsWith("chat:")) page.resumeChat(action.slice(5))
            else if (action === "talk") page.talkRequested()
            else if (action === "fix") session.startFixing()
            else page.takeFocus()
        })
    }
    function waitForShow() {
        if (!controls) return
        session.request("GET", "/app/wait?seen=" + count + "&panel_seen=" + presses, null, data => {
            if (presses >= 0 && data.panel_presses > presses && expanded && !holdOpen) hideRequested()
            const recent = count < 0 ? data.age >= 0 && data.age < 15 && data.age * 1000 <= Date.now() - controls.launchedAt : data.count > count
            presses = data.panel_presses ?? -1
            count = data.count
            if (recent) activate(data.action || "open", false)
            retry.interval = 100
            retry.restart()
        }, () => {
            retry.interval = 2500
            retry.restart()
        })
    }
    function initialize() {
        if (started || !controls) return
        started = true
        controls.icon(trayImage, tooltip)
        activate(controls.initial, true)
        waitForShow()
    }
    onTrayImageChanged: if (started && controls) controls.icon(trayImage, tooltip)
    onTooltipChanged: if (started && controls) controls.icon(trayImage, tooltip)
    Timer { id: retry; onTriggered: listener.waitForShow() }
    Timer { interval: 700; running: !listener.started && !!listener.controls; onTriggered: listener.initialize() }
    Component.onCompleted: if (session.uiLoaded) initialize()
    Connections {
        target: listener.controls
        function onActivate(action) { listener.activate(action, false) }
    }
    Connections {
        target: listener.session
        function onUiLoadedChanged() { if (listener.session.uiLoaded) listener.initialize() }
    }
}
