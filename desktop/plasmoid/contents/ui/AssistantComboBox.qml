/*
    SPDX-License-Identifier: MIT
*/
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as Plasma

// Keep Plasma's closed control, keyboard navigation and popup. The popup has
// its own visual parent, so its options take their theme from the picker.
// One layout for mouse and touch (roadmap Phase 27): the closed box and each
// option are at least Look.qml's `touchTarget` tall, the open list shows about
// ten options, and a long list (`findable`, more than 15) starts with a "Find…"
// field that scrolls to the first option containing what is typed.
Plasma.ComboBox {
    id: picker
    readonly property var inheritedTheme: Look.controlTheme(parent, Kirigami.Theme.highlightColor)
    property bool nativeLook: inheritedTheme.nativeLook
    property color accent: inheritedTheme.accent
    readonly property bool findable: count > 15

    implicitWidth: Math.max(Kirigami.Units.gridUnit * 4,
                            labelMetrics.advanceWidth + leftPadding + rightPadding)
    implicitHeight: Math.max(Look.touchTarget,
                             Math.max(labelMetrics.height, implicitIndicatorHeight) + topPadding + bottomPadding)
    TextMetrics { id: labelMetrics; text: picker.displayText; font: picker.font }
    popup.implicitHeight: Math.min(popup.contentItem.implicitHeight + popup.topPadding + popup.bottomPadding,
                                   Kirigami.Units.gridUnit * 20)

    /** Scrolls the open list to the first option containing `text` (any case). */
    function findOption(text) {
        const wanted = text.trim().toLowerCase();
        if (!wanted)
            return -1;
        for (let index = 0; index < count; ++index) {
            if (String(textAt(index)).toLowerCase().indexOf(wanted) >= 0) {
                popup.contentItem.positionViewAtIndex(index, ListView.Center);
                return index;
            }
        }
        return -1;
    }
    Binding {
        target: picker.popup.contentItem
        property: "header"
        value: picker.findable ? findHeader : null
    }
    Binding {
        target: picker.popup.contentItem
        property: "headerPositioning"
        value: ListView.OverlayHeader
    }
    Component {
        id: findHeader
        ThemedControls.TextField {
            objectName: "comboFind"
            z: 2
            width: ListView.view ? ListView.view.width : implicitWidth
            placeholderText: Messages.i18n("Find…")
            onTextChanged: picker.findOption(text)
            Keys.onReturnPressed: {
                const found = picker.findOption(text);
                if (found >= 0) {
                    picker.currentIndex = found;
                    picker.activated(found);
                    picker.popup.close();
                }
            }
        }
    }

    ThemedControls.Plate {
        control: picker
        themeOwner: picker
        highlighted: picker.hovered || picker.down
    }

    delegate: ThemedControls.ItemDelegate {
        required property int index
        themeOwner: picker
        width: ListView.view.width
        text: picker.textAt(index)
        highlighted: picker.highlightedIndex === index
    }

    PopupControlBackground {
        parent: picker.popup.background
        anchors.fill: parent
        visible: !picker.nativeLook
        accent: picker.accent
        raised: true
    }
}
