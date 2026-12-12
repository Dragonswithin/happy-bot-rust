import QtQuick
import QtQuick.Controls as Controls

Controls.ApplicationWindow {
    id: window
    objectName: "happyBotApp"
    title: qsTr("Happy Bot Search")
    // Let the saved layout determine the first Wayland window size.
    visible: !session.connecting || startup.expired
    Timer {
        id: startup
        property bool expired: false
        interval: 250
        running: session.connecting
        onTriggered: expired = true
    }
    width: Math.min(page.implicitWidth, Screen.desktopAvailableWidth)
    height: Math.min(Math.max(minimumHeight, page.implicitHeight), Screen.desktopAvailableHeight)
    color: session.theme.surface
    minimumWidth: 350
    minimumHeight: 320
    readonly property alias session: session
    readonly property alias page: page
    SearchSession { id: session }
    SearchPage {
        id: page
        anchors.fill: parent
        session: window.session
        onCloseRequested: window.close()
    }
    onVisibleChanged: if (visible) Qt.callLater(page.takeFocus)
}
