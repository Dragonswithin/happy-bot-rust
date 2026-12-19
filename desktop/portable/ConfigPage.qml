// SPDX-License-Identifier: MIT
// The portable build's stand-in for KCM.SimpleKCM (stage-portable.py swaps
// it in): a scrolling page whose single child fills the available width.
// The Plasma package uses the real SimpleKCM (ui/ConfigPage.qml).
import QtQuick
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami

Controls.ScrollView {
    id: page
    clip: true
    // Detach implicit geometry from the loaded form's width-dependent wrapping.
    implicitWidth: Kirigami.Units.gridUnit * 32
    implicitHeight: Kirigami.Units.gridUnit * 26
    contentWidth: availableWidth
    contentHeight: contentChildren[0]?.implicitHeight ?? 0
    // Match KCM.SimpleKCM, the reference settings page: Breeze's 6 px child
    // margins, with room for the scroll bar only while it is shown.
    padding: 6
    rightPadding: padding + (Controls.ScrollBar.vertical.visible ? Controls.ScrollBar.vertical.width : 0)
    Controls.ScrollBar.horizontal.policy: Controls.ScrollBar.AlwaysOff
    Binding {
        target: page.contentChildren[0] ?? null
        property: "width"
        value: page.availableWidth
        when: page.contentChildren.length > 0
    }
}
