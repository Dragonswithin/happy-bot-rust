import QtQuick
import QtQuick.Controls as Controls
Controls.ToolButton {
    id: link
    property color normalColor: Theme.linkColor
    property alias verticalAlignment: title.verticalAlignment
    property alias elide: title.elide
    contentItem: Controls.Label {
        id: title
        color: link.normalColor
        text: link.text
        font.underline: link.hovered || link.visualFocus
        textFormat: Text.PlainText
    }
}
