import QtQuick
import QtQuick.Controls as Controls

Controls.ApplicationWindow {
    id: window
    objectName: "happyBotApp"
    title: qsTr("Happy Bot Search")
    visible: true
    width: Math.min(690, Screen.desktopAvailableWidth)
    height: Math.min(500, Screen.desktopAvailableHeight)
    minimumWidth: 350
    minimumHeight: 320
    readonly property alias session: session
    readonly property alias page: page
    SearchSession { id: session }
    SearchPage {
        id: page
        anchors.fill: parent
        session: window.session
    }
    Component.onCompleted: Qt.callLater(page.takeFocus)
}
