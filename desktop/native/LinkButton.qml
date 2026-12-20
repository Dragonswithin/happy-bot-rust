import QtQuick
import QtQuick.Controls as Controls
import ".." as Happy
ThemedControls.Action {
    id: link
    property color normalColor: Theme.linkColor
    property alias verticalAlignment: title.verticalAlignment
    property alias elide: title.elide
    contentItem: Controls.Label {
        id: title
        color: !link.enabled ? Theme.disabledTextColor
            : Happy.Look.statusInk(link.normalColor, Theme.backgroundColor, Theme.textColor)
        text: link.text
        font.underline: link.hovered || link.visualFocus
        textFormat: Text.PlainText
    }
}
