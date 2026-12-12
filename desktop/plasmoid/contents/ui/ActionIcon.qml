// SPDX-License-Identifier: MIT
import QtQuick
import QtQuick.Controls.impl as ControlsImpl
import org.kde.kirigami as Kirigami

// Bundled action artwork follows the foreground even with software rendering.
Item {
    id: icon
    required property var source
    required property color accent
    property string fallback: ""
    readonly property bool bundled: String(source).startsWith(Qt.resolvedUrl("../images/actions/").toString())
    readonly property bool valid: bundled ? artwork.status === Image.Ready : desktopIcon.valid
    readonly property color ink: Look.iconInk(Kirigami.Theme.textColor, accent)
    ControlsImpl.IconImage {
        id: artwork
        anchors.fill: parent
        source: icon.bundled ? icon.source : ""
        sourceSize: Qt.size(width, height)
        color: icon.ink
        visible: icon.bundled
    }
    Kirigami.Icon {
        id: desktopIcon
        anchors.fill: parent
        source: icon.bundled ? "" : icon.source
        fallback: icon.fallback
        visible: !icon.bundled
    }
}
