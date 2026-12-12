// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

Flow {
    id: presets
    property var values: []
    signal chosen(int value)
    Layout.fillWidth: true
    spacing: Kirigami.Units.smallSpacing
    Repeater {
        model: presets.values
        ThemedControls.Button {
            required property var modelData
            text: modelData[1]
            onClicked: presets.chosen(modelData[0])
        }
    }
}
