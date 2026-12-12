/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

QQC2.Menu {
    id: menu
    readonly property var inheritedTheme: Look.controlTheme(parent, Kirigami.Theme.highlightColor)
    property bool nativeLook: inheritedTheme.nativeLook
    property color accent: inheritedTheme.accent

    readonly property Item mascotSurface: PopupControlBackground {
        parent: menu.background
        anchors.fill: parent
        visible: !menu.nativeLook
        nativeLook: menu.nativeLook
        accent: menu.accent
        raised: true
    }
}
