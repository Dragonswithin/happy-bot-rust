// SPDX-License-Identifier: MIT
import QtQuick
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami

Controls.ScrollView {
    id: page
    clip: true
    contentWidth: availableWidth
    contentHeight: contentChildren[0]?.implicitHeight ?? 0
    padding: Kirigami.Units.largeSpacing
    rightPadding: padding + Kirigami.Units.gridUnit
    Controls.ScrollBar.horizontal.policy: Controls.ScrollBar.AlwaysOff
    Binding {
        target: page.contentChildren[0] ?? null
        property: "width"
        value: page.availableWidth
        when: page.contentChildren.length > 0
    }
}
