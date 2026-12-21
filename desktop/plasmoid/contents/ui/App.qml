// SPDX-License-Identifier: MIT
import QtQuick
import QtQuick.Controls as Controls

Controls.ApplicationWindow {
    id: window
    objectName: "happyBotApp"
    property var controls: null
    readonly property bool resident: !!controls && controls.initial === "start" && controls.hasTray
    property bool showing: !resident
    title: qsTr("Happy Bot")
    visible: showing && (session.uiLoaded || session.status === "offline" || startup.expired)
    Timer {
        id: startup
        property bool expired: false
        interval: 600
        running: !window.visible
        onTriggered: expired = true
    }
    width: Math.min(Math.max(minimumWidth, page.implicitWidth), Screen.desktopAvailableWidth)
    height: Math.min(Math.max(minimumHeight, page.implicitHeight), Screen.desktopAvailableHeight)
    // Popup geometry must be set when the surface is first mapped. A fixed
    // request also tells tiling compositors that this window should float.
    minimumWidth: Math.min(Math.max(350, page.implicitWidth), Screen.desktopAvailableWidth)
    minimumHeight: Math.min(Math.max(232, page.implicitHeight), Screen.desktopAvailableHeight)
    maximumWidth: minimumWidth
    maximumHeight: minimumHeight
    color: page.color
    readonly property alias session: session
    readonly property alias page: page
    AssistantSession { id: session; nudges: cue.nudgesEnabled ? cue.nudges : [] }
    ActivityMonitor { id: cue; session: window.session; running: !!window.controls }
    AppActivation {
        id: activation
        controls: window.controls
        page: window.page
        activity: cue
        expanded: window.visible
        holdOpen: true
        onShowRequested: {
            window.showing = true
            window.showNormal()
            window.requestActivate()
        }
        onHideRequested: {
            if (window.resident) window.hide()
            else window.showMinimized()
        }
        onNewChatRequested: {
            session.stopFinding()
            session.newChat()
            page.clearInput()
            showRequested()
        }
        onFeedbackRequested: page.activate({location: "https://github.com/Dragonswithin/happy-bot-rust/issues"})
    }
    onClosing: close => {
        if (resident) {
            close.accepted = false
            window.hide()
        }
    }
    AssistantPage {
        id: page
        anchors.fill: parent
        session: window.session
        shown: window.visible
        onRevealRequested: activation.showRequested("open")
        onCloseRequested: window.close()
    }
    onVisibleChanged: {
        if (!visible) return
        Qt.callLater(page.takeFocus)
        // The open sound, as the original plays it whenever Happy Bot opens.
        if (!activation.openingForVoice && !session.listening)
            session.request("POST", "/sound/play", { event: "open" }, () => {}, () => {})
    }
}
