/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * The chat window's warning while Skynet mode is on (`AssistantSession.skynetMode`,
 * from the daemon's `/health`): the emblem (SkynetEmblem.qml) and a sentence
 * saying every action runs without asking and where to turn it off
 * (SkynetSection.qml on the Advanced page). ResultsView.qml places it under
 * the title row, so it shows in the panel popup and the floating window
 * alike, on every page.
 *
 * Its colours are the theme's warning colour over the window, so it reads
 * in Native and in each mascot theme; it is an accessible alert, not a control.
 */
Rectangle {
    id: banner

    objectName: "skynetBanner"
    implicitHeight: row.implicitHeight + Kirigami.Units.smallSpacing * 2
    radius: Kirigami.Units.cornerRadius * 2
    color: Qt.alpha(Kirigami.Theme.negativeTextColor, 0.14)
    border.color: Qt.alpha(Kirigami.Theme.negativeTextColor, 0.6)
    Accessible.role: Accessible.AlertMessage
    Accessible.name: title.text + " " + body.text

    RowLayout {
        id: row
        anchors.fill: parent
        anchors.margins: Kirigami.Units.smallSpacing
        spacing: Kirigami.Units.smallSpacing

        SkynetEmblem {
            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
            Layout.preferredHeight: Layout.preferredWidth
            Layout.alignment: Qt.AlignTop
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            spacing: 0
            QQC2.Label {
                id: title
                Layout.fillWidth: true
                text: Messages.i18n("Skynet mode is on")
                font.weight: Font.Bold
                color: Kirigami.Theme.negativeTextColor
                elide: Text.ElideRight
                Accessible.ignored: true
            }
            QQC2.Label {
                id: body
                Layout.fillWidth: true
                text: Messages.i18n("Every action runs without asking, including deleting files and changing the system. Turn it off in Settings, Advanced.")
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                Accessible.ignored: true
            }
        }
    }
}
