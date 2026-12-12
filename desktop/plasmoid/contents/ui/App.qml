// SPDX-License-Identifier: MIT
import QtQuick
import QtQuick.Controls as Controls

Controls.ApplicationWindow {
    id: window
    objectName: "happyBotApp"
    title: qsTr("Happy Bot")
    visible: session.uiLoaded || session.status === "offline" || startup.expired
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
    AssistantSession { id: session }
    AssistantPage {
        id: page
        anchors.fill: parent
        session: window.session
        shown: window.visible
        onCloseRequested: window.close()
    }
    onVisibleChanged: if (visible) Qt.callLater(page.takeFocus)
}
