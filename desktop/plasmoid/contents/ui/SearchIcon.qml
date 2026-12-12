// Desktop icons for files and Native mode. Match the KDE action artwork
// and mascot in custom themes. Only known resource names become local URLs.
import QtQuick
import QtQuick.Controls.impl as Impl

Item {
    id: icon
    required property var theme
    property string name: ""
    property string action: ""
    property bool assistant: false
    property bool symbolic: false
    property string fallback: "•"
    readonly property var actions: ({
        files: "folder-open-symbolic", web: "globe-symbolic", calculate: "formula-symbolic",
        help: "help-contents-symbolic", calendar: "view-calendar-symbolic",
        quick: "configure-symbolic", tasks: "view-task-symbolic", system: "speedometer-symbolic",
        pictures: "draw-brush-symbolic", fix: "document-edit-symbolic",
        "conversations-show": "sidebar-collapse-left-symbolic"
    })
    readonly property bool robot: assistant && !theme.nativeLook
    readonly property bool bundled: !theme.nativeLook && actions[action] !== undefined
    readonly property string iconName: assistant ? "tools-wizard" : actions[action] ?? name
    readonly property bool loaded: robot ? artwork.status === Image.Ready : symbol.status === Image.Ready
    implicitWidth: theme.smallIcon
    implicitHeight: implicitWidth
    Accessible.ignored: true

    Image {
        id: artwork
        anchors.fill: parent
        sourceSize: Qt.size(width, height)
        fillMode: Image.PreserveAspectFit
        source: icon.robot ? icon.theme.artwork : ""
        visible: icon.robot
    }
    Impl.IconImage {
        id: symbol
        anchors.fill: parent
        sourceSize: Qt.size(width, height)
        fillMode: Image.PreserveAspectFit
        visible: !icon.robot
        name: icon.bundled || icon.robot || !/^[a-zA-Z0-9_.+-]+$/.test(icon.iconName) ? "" : icon.iconName
        source: icon.bundled ? Qt.resolvedUrl("../images/actions/" + icon.action + ".svg") : ""
        color: icon.bundled ? icon.theme.iconInk : icon.symbolic ? icon.theme.text : "transparent"
    }
    Text {
        anchors.centerIn: parent
        visible: !icon.loaded
        color: icon.theme.text
        text: icon.assistant ? "✦" : icon.fallback
        textFormat: Text.PlainText
        font.pixelSize: Math.max(10, Math.round(icon.height * 0.8))
    }
}
