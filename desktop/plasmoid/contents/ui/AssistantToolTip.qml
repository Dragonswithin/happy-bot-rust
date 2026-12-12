/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

/**
 * Happy Bot's tool tip, drawn in the window's look (`nativeLook`, `accent`; a mascot surface unless Native).
 * Each user decides when it shows (`visible`, usually on hover or keyboard focus).
 *
 * A finger has no hover, but Qt treats a touch as one and the "hover" stays after the finger lifts, so a tip
 * would pop up after a tap and stay (found with a virtual touchscreen, roadmap Phase 27). While the window's
 * last press was a finger's (ResultsView.qml `fingerInput`, found up the parent chain), the tip waits forever
 * instead of its delay; the next mouse use brings tips back.
 */
QQC2.ToolTip {
    id: tip
    // The nearest ResultsView's `fingerInput`, or false outside one (the settings windows).
    readonly property bool afterFinger: {
        for (let item = tip.parent; item; item = item.parent) {
            if (item.fingerInput !== undefined)
                return item.fingerInput;
        }
        return false;
    }
    readonly property var inheritedTheme: Look.controlTheme(parent, parent ? parent.Kirigami.Theme.highlightColor : Look.Kirigami.Theme.highlightColor)
    property bool nativeLook: inheritedTheme.nativeLook
    property color accent: inheritedTheme.accent

    Kirigami.Theme.colorSet: nativeLook ? Kirigami.Theme.Tooltip : Kirigami.Theme.Window
    delay: afterFinger ? 2147483647 : Kirigami.Units.toolTipDelay
    padding: Kirigami.Units.largeSpacing
    width: Math.min(implicitWidth, Kirigami.Units.gridUnit * 20)
    contentItem: QQC2.Label {
        text: tip.text
        textFormat: Text.PlainText
        font: tip.font
        color: Kirigami.Theme.textColor
        wrapMode: Text.Wrap
    }
    readonly property Item mascotSurface: PopupControlBackground {
        parent: tip.background
        anchors.fill: parent
        visible: !tip.nativeLook
        nativeLook: tip.nativeLook
        accent: tip.accent
        raised: true
    }
}
