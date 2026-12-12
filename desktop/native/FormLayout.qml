import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as Controls
import QtQml.Models

ColumnLayout {
    id: form
    spacing: Units.largeSpacing
    // Labels use the field's top margin, including in narrow setup windows.
    // Keep label delegates out of the field and the layout's own children.
    Item {
        id: labels
        Layout.preferredHeight: 0
        Layout.preferredWidth: 0
        Instantiator {
            model: form.children.filter(c => c.formLabel !== undefined)
            delegate: Controls.Label {
                id: caption
                required property var modelData
                parent: labels
                visible: modelData.visible && !!modelData.formLabel
                text: modelData.formLabel
                wrapMode: Text.Wrap
                width: form.width
                x: -labels.x
                y: modelData.y - labels.y - implicitHeight - Units.smallSpacing
                font: Theme.smallFont
                Binding {
                    target: caption.modelData.Layout
                    property: "topMargin"
                    value: caption.modelData.formLabel ? caption.implicitHeight + Units.smallSpacing : 0
                }
            }
        }
    }
}
