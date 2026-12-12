import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

Controls.Dialog {
    id: options
    objectName: "appearanceDialog"
    required property var theme
    property string lastMascot: "pip"
    readonly property var styles: Object.keys(theme.accents)
    readonly property color controlAccent: theme.nativeLook ? theme.accent : theme.focusColor

    title: qsTr("Appearance")
    modal: true
    focus: true
    width: Math.min(385, parent.width - 18)
    x: (parent.width - width) / 2
    y: (parent.height - height) / 2
    palette.highlight: controlAccent
    palette.highlightedText: theme.readable(theme.selectedText, controlAccent, 4.5)
    onOpened: {
        lastMascot = theme.nativeLook ? (theme.ui.robot_style || "pip") : theme.style
        nativeSwitch.forceActiveFocus(Qt.TabFocusReason)
    }
    contentItem: ColumnLayout {
        spacing: 12
        Controls.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: qsTr("Preview a style for this window. Your saved settings stay unchanged.")
            color: options.theme.text
        }
        Controls.CheckBox {
            id: nativeSwitch
            objectName: "nativeSwitch"
            text: qsTr("Use native desktop style")
            checked: options.theme.nativeLook
            palette.highlight: options.controlAccent
            Layout.minimumHeight: 36
            AccentBackground { theme: options.theme; flat: true; drawLabel: false }
            onToggled: {
                options.theme.preview = checked ? "native" : options.lastMascot
            }
        }
        RowLayout {
            Layout.fillWidth: true
            enabled: !options.theme.nativeLook
            Controls.Label {
                text: qsTr("Mascot accent")
                Layout.fillWidth: true
            }
            Controls.ComboBox {
                id: mascot
                objectName: "mascotChoice"
                Accessible.name: qsTr("Mascot accent")
                model: options.styles.map(value => value[0].toUpperCase() + value.slice(1))
                currentIndex: options.styles.indexOf(options.lastMascot)
                palette.highlight: options.controlAccent
                Layout.minimumHeight: 36
                Layout.minimumWidth: 120
                AccentBackground { theme: options.theme; picker: true }
                // The popup is a separate visual tree. Bind each delegate to
                // the open dialog so a live preview reaches it too.
                delegate: Controls.ItemDelegate {
                    id: option
                    required property int index
                    objectName: "accentOption" + index
                    width: ListView.view ? ListView.view.width : mascot.width
                    height: Math.max(36, implicitHeight)
                    text: mascot.textAt(index)
                    highlighted: index === mascot.highlightedIndex
                    background: Rectangle {
                        radius: 5
                        color: option.highlighted ? options.theme.selected : options.theme.base
                        border.width: option.highlighted ? 1 : 0
                        border.color: options.theme.focusColor
                    }
                    contentItem: RowLayout {
                        spacing: 8
                        Rectangle {
                            implicitWidth: 12
                            implicitHeight: 12
                            radius: 6
                            color: options.theme.accents[options.styles[option.index]]
                            border.color: options.theme.rule
                        }
                        Controls.Label {
                            Layout.fillWidth: true
                            text: option.text
                            elide: Text.ElideRight
                            color: option.highlighted ? options.theme.selectedText : options.theme.ink
                        }
                    }
                }
                onActivated: index => {
                    options.lastMascot = options.styles[index]
                    options.theme.preview = options.lastMascot
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Controls.Button {
                objectName: "useSavedStyle"
                text: qsTr("Use saved style")
                Layout.minimumHeight: 36
                AccentBackground { theme: options.theme }
                enabled: options.theme.preview.length > 0
                onClicked: {
                    options.theme.preview = ""
                    options.lastMascot = options.theme.ui.robot_style || "pip"
                }
            }
            Item { Layout.fillWidth: true }
            Controls.Button {
                objectName: "finishAppearance"
                text: qsTr("Done")
                Layout.minimumHeight: 36
                AccentBackground { theme: options.theme; primary: true }
                onClicked: options.close()
            }
        }
    }
}
