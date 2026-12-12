import QtQuick
import QtQuick.Controls.impl as Impl

Item {
    id: icon
    property var source: ""
    property string fallback: ""
    property bool isMask: false
    property color color: isMask ? Theme.textColor : "transparent"
    readonly property string path: String(source || "")
    readonly property bool local: path.startsWith("file:") || path.startsWith("qrc:") || path.startsWith("/")
    readonly property bool valid: themed.status === Image.Ready || backup.status === Image.Ready
    implicitWidth: Units.iconSizes.smallMedium
    implicitHeight: implicitWidth
    Impl.IconImage {
        id: themed
        anchors.fill: parent
        name: icon.local ? "" : icon.path
        source: icon.local ? icon.path : ""
        sourceSize: Qt.size(width, height)
        color: icon.color
    }
    Impl.IconImage {
        id: backup
        anchors.fill: parent
        name: themed.status === Image.Ready ? "" : icon.fallback
        sourceSize: Qt.size(width, height)
        color: icon.color
    }
}
