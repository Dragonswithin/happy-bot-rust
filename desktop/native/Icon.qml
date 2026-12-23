// Kirigami's icon item for Qt controls: `source` is a name of the icon theme, a
// local file or, on Windows, the address of an application, whose own icon the
// host draws (`ShellIcons` in desktop/bridge/winhost.h). `fallback` is a name for
// when there is none; an application has the general one for programs without it. An
// icon of one color takes `color`, or the text color without one. A colored icon keeps
// its own colors (Bridge.Icons), and a file does so unless `isMask` is set.
import QtQuick
import QtQuick.Controls.impl as Impl
import "../HappyBot/Bridge" as Bridge

Item {
    id: icon
    property var source: ""
    property string fallback: ""
    property bool isMask: false
    property bool active: false  // Plasma brightens an icon under the pointer; Qt's loader does not
    property color color: isMask ? Theme.textColor : "transparent"
    readonly property color ink: color.a > 0 ? color : Theme.textColor
    readonly property string path: {
        const name = String(source || "")
        return name.startsWith("shell:") ? "image://shell/" + encodeURIComponent(name) : name
    }
    readonly property bool local: path.startsWith("image:") || path.startsWith("file:") || path.startsWith("qrc:") || path.startsWith("/")
    readonly property bool valid: themed.status === Image.Ready || backup.status === Image.Ready
    implicitWidth: Units.iconSizes.smallMedium
    implicitHeight: implicitWidth
    Impl.IconImage {
        id: themed
        anchors.fill: parent
        name: icon.local ? "" : icon.path
        source: icon.local ? icon.path : ""
        sourceSize: Qt.size(width, height)
        color: icon.local ? (icon.isMask ? icon.color : "transparent") : Bridge.Icons.plain(name, width) ? icon.ink : "transparent"
    }
    Impl.IconImage {
        id: backup
        anchors.fill: parent
        // It would keep showing its picture after `name` is cleared.
        visible: themed.status !== Image.Ready
        name: visible ? icon.fallback || (icon.path.startsWith("image://shell/") ? "application-x-executable" : "") : ""
        sourceSize: Qt.size(width, height)
        color: Bridge.Icons.plain(name, width) ? icon.ink : "transparent"
    }
}
