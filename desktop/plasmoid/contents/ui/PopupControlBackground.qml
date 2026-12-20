/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import org.kde.kirigami as Kirigami

Rectangle {
    id: surface
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    property bool highlighted: false
    property bool emphasized: false
    property bool raised: false

    radius: Kirigami.Units.cornerRadius * 2
    color: nativeLook && !highlighted ? Kirigami.Theme.backgroundColor
        : Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(accent, highlighted ? 0.24 : 0.13))
    border.width: 1
    border.color: emphasized ? accent : Qt.alpha(nativeLook ? Kirigami.Theme.textColor : accent, 0.38)

    // The software renderer can leave a ShadowedRectangle outside the
    // viewport after scrolling. Only menus and tooltips need a shadow.
    Loader {
        anchors.fill: parent
        z: -1
        active: surface.raised
        sourceComponent: Kirigami.ShadowedRectangle {
            radius: surface.radius
            color: "transparent"
            shadow.yOffset: 2
            shadow.color: Qt.rgba(0, 0, 0, 0.27)
            shadow.size: 8
        }
    }
}
