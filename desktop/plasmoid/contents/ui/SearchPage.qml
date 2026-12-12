import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

Rectangle {
    id: page
    required property var session
    readonly property var theme: session.theme
    readonly property alias bar: bar
    readonly property alias options: options
    signal dismissed()

    implicitWidth: 640
    implicitHeight: 460
    color: theme.surface

    function takeFocus() { bar.takeFocus() }
    ColumnLayout {
        anchors.fill: parent
        anchors.margins: Math.min(20, page.width / 24)
        spacing: 12

        RowLayout {
            Layout.fillWidth: true
            spacing: 12
            Controls.Label {
                text: qsTr("Happy Bot")
                font.pointSize: Qt.application.font.pointSize + 5
                font.weight: Font.DemiBold
                color: page.theme.text
            }
            Rectangle {
                visible: page.session.ready && page.width > 450
                color: page.theme.badge
                radius: height / 2
                implicitHeight: label.implicitHeight + 9
                implicitWidth: label.implicitWidth + 20
                Controls.Label {
                    id: label
                    anchors.centerIn: parent
                    text: page.session.sourceName
                    color: page.theme.badgeText
                }
            }
            Item { Layout.fillWidth: true }
            Controls.Button {
                objectName: "appearanceButton"
                text: qsTr("Appearance…")
                palette.highlight: options.controlAccent
                Layout.minimumHeight: 36
                AccentBackground { theme: page.theme }
                onClicked: options.open()
            }
        }
        SearchField {
            id: bar
            session: page.session
            Layout.fillWidth: true
            onEscaped: page.dismissed()
        }
        SearchResults {
            Layout.fillWidth: true
            Layout.fillHeight: true
            session: page.session
        }
        Controls.Label {
            Layout.fillWidth: true
            text: qsTr("↑ ↓  Select     Enter  Open     Esc  Clear")
            horizontalAlignment: Text.AlignHCenter
            color: page.theme.readable(page.theme.quiet, page.color, 4.5)
            elide: Text.ElideRight
        }
    }
    AppearanceDialog {
        id: options
        theme: page.theme
        onClosed: bar.takeFocus()
    }
    Shortcut {
        sequence: "Ctrl+L"
        enabled: !options.visible
        onActivated: {
            bar.takeFocus()
            bar.input.selectAll()
        }
    }
    Shortcut {
        sequence: "Ctrl+,"
        onActivated: options.open()
    }
}
