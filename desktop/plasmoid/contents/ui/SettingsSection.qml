// SPDX-License-Identifier: MIT
// Groups one settings task, using the start screen's rounded surfaces and mascot tint.
pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

QQC2.Control {
    id: card

    required property string title
    required property string iconName
    property var appearance
    readonly property var cardTheme: appearance ? Look.themeFromPreferences(appearance, Kirigami.Theme.highlightColor)
                                                : Look.controlTheme(parent, Kirigami.Theme.highlightColor)
    readonly property bool nativeLook: cardTheme.nativeLook
    readonly property color accent: cardTheme.accent
    property bool embedded: false
    property string description: ""
    property Component headerArtwork
    default property alias contents: body.data

    Layout.fillWidth: true
    Layout.minimumWidth: 0
    padding: embedded ? 0 : Kirigami.Units.largeSpacing * 1.5
    topPadding: padding
    bottomPadding: padding
    leftPadding: padding
    rightPadding: padding
    background: Rectangle {
        visible: !card.embedded
        radius: Kirigami.Units.cornerRadius * 2
        color: Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(Kirigami.Theme.textColor, 0.025))
        border.color: Qt.alpha(Kirigami.Theme.textColor, 0.15)
    }
    contentItem: ColumnLayout {
        spacing: Kirigami.Units.largeSpacing
        RowLayout {
            visible: !card.embedded
            Layout.fillWidth: true
            spacing: Kirigami.Units.largeSpacing
            Rectangle {
                visible: !card.headerArtwork
                Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                Layout.preferredHeight: Layout.preferredWidth
                radius: Kirigami.Units.cornerRadius * 2
                color: Qt.alpha(card.accent, 0.18)
                Kirigami.Icon {
                    anchors.centerIn: parent
                    width: Kirigami.Units.iconSizes.smallMedium
                    height: width
                    source: card.iconName.endsWith("-symbolic") ? card.iconName : card.iconName + "-symbolic"
                    fallback: card.iconName.replace(/-symbolic$/, "")
                    isMask: true
                    color: card.nativeLook ? Kirigami.Theme.textColor : Look.iconInk(Kirigami.Theme.textColor, card.accent)
                    Accessible.ignored: true
                }
            }
            ColumnLayout {
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                spacing: Kirigami.Units.smallSpacing
                Kirigami.Heading {
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    level: 3
                    font.weight: Font.DemiBold
                    text: card.title
                    wrapMode: Text.Wrap
                }
                QQC2.Label {
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    visible: card.description.length > 0
                    text: card.description
                    color: Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(Kirigami.Theme.textColor, 0.80))
                    wrapMode: Text.Wrap
                }
            }
            Loader {
                visible: active
                active: card.headerArtwork !== null
                sourceComponent: card.headerArtwork
                Layout.preferredWidth: Kirigami.Units.gridUnit * 4
                Layout.preferredHeight: Layout.preferredWidth
            }
        }
        ColumnLayout {
            id: body
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            spacing: Kirigami.Units.smallSpacing
        }
    }
}
