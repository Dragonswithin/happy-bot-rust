/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3

/**
 * What the text typed on Home is (AssistantSession `startMatch`), shown in a panel attached to the input box
 * wherever the box is (ResultsView.qml places it below the box, or above it in the window's lower half), over
 * Home's cards rather than in their layout, so the window does not grow (the maintainer, 2026-11-30):
 *
 * - a web address (`webAddress`, barInput.js `isWebAddress`): Enter opens "Search the web" with it rather
 *   than asking (main.qml `openWebSearch`);
 * - an instant command (`command`, a quick result or null): Enter does it now rather than asking (main.qml,
 *   `commandDelay`);
 * - both lines end in a button ("Search", "Do it") that does what Enter does (`enterChosen`), so a finger with
 *   the on-screen keyboard closed needs no Enter (roadmap Phase 27);
 * - answers and characters (`answers`, quick results whose action copies them: a sum, conversion, date, time
 *   elsewhere or a character's name), each copied with a click (`answerChosen`, marked "Copied" by `copied`);
 *   Enter then opens the Calculate page with the text (main.qml);
 * - applications whose name matches (`apps`, as "Find a file" lists them), each started with a click
 *   (`appChosen`).
 *
 * `shown` says whether there is anything to show. Taller than `maximumHeight`, the panel scrolls.
 */
Rectangle {
    id: panel

    property string webAddress: ""
    property var command: null
    property var answers: []
    property var apps: []
    property string copied: ""  // the answer copied from here last, marked as such
    property color accent: Kirigami.Theme.highlightColor
    property real maximumHeight: Infinity
    signal answerChosen(var hit)
    signal enterChosen()  // "Search" or "Do it": what Enter in the box does now
    signal appChosen(var hit)
    onAnswersChanged: copied = ""

    readonly property bool shown: webAddress.length > 0 || command !== null || answers.length > 0 || apps.length > 0
    visible: shown
    implicitHeight: Math.min(maximumHeight, column.implicitHeight + 2 * Kirigami.Units.smallSpacing)
    radius: Kirigami.Units.cornerRadius * 2
    color: Kirigami.Theme.backgroundColor
    border.color: Qt.alpha(panel.accent, 0.6)
    border.width: 1
    clip: true

    Flickable {
        anchors.fill: parent
        anchors.margins: Kirigami.Units.smallSpacing
        contentHeight: column.implicitHeight
        boundsBehavior: Flickable.StopAtBounds
        interactive: contentHeight > height
        clip: true

        ColumnLayout {
            id: column
            width: parent.width
            spacing: Kirigami.Units.smallSpacing

            // A web address: Enter searches the web for it.
            RowLayout {
                objectName: "startWebAddress"
                visible: panel.webAddress.length > 0
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
                Accessible.role: Accessible.StaticText
                Accessible.name: visible ? Messages.i18n("Enter searches the web for %1", panel.webAddress) : ""
                Kirigami.Icon {
                    source: "globe"
                    implicitWidth: Kirigami.Units.iconSizes.smallMedium
                    implicitHeight: implicitWidth
                }
                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    text: Messages.i18n("Enter searches the web for %1", panel.webAddress)
                    font.weight: Font.DemiBold
                    elide: Text.ElideMiddle
                    textFormat: Text.PlainText
                }
                ThemedControls.ToolButton {  // the same as Enter, for a finger (roadmap Phase 27)
                    objectName: "startWebAddressGo"
                    icon.name: "go-next"
                    text: Messages.i18n("Search")
                    display: QQC2.AbstractButton.TextBesideIcon
                    onClicked: panel.enterChosen()
                }
            }

            // An instant command typed on the start screen ("timer 10m"): Enter runs it at once (main.qml, `commandDelay`).
            RowLayout {
                objectName: "startCommand"
                visible: panel.command !== null
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
                Accessible.role: Accessible.StaticText
                Accessible.name: visible ? Messages.i18n("Enter does this now: %1", panel.command.title) : ""

                Kirigami.Icon {
                    source: panel.command ? panel.command.icon || "system-run" : ""
                    implicitWidth: Kirigami.Units.iconSizes.smallMedium
                    implicitHeight: implicitWidth
                }
                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    text: panel.command ? Messages.i18n("Enter does this now: %1", panel.command.title) : ""
                    font.weight: Font.DemiBold
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                }
                ThemedControls.ToolButton {  // the same as Enter, for a finger (roadmap Phase 27)
                    objectName: "startCommandGo"
                    icon.name: "go-next"
                    text: Messages.i18n("Do it")
                    display: QQC2.AbstractButton.TextBesideIcon
                    onClicked: panel.enterChosen()
                }
            }

            // Answers for the typed text ("12*7+3", "5 km in miles", "euro sign"), shown before Enter; a click copies one.
            Repeater {
                model: panel.answers
                PlasmaComponents3.ItemDelegate {
                    id: answerRow
                    required property var modelData
                    required property int index
                    readonly property bool justCopied: panel.copied === modelData.action.target
                    objectName: "startAnswer-" + index
                    Layout.fillWidth: true
                    Accessible.name: Messages.i18n("%1. Tap or click to copy.", modelData.title)
                    onClicked: {
                        panel.copied = modelData.action.target;
                        panel.answerChosen(modelData);
                    }
                    background: Rectangle {
                        radius: Kirigami.Units.cornerRadius * 2
                        color: Qt.alpha(answerRow.hovered || answerRow.down ? panel.accent : Kirigami.Theme.textColor,
                                        answerRow.down ? 0.16 : answerRow.hovered ? 0.10 : 0.035)
                        border.color: answerRow.visualFocus ? panel.accent : Qt.alpha(Kirigami.Theme.textColor, 0.14)
                    }
                    contentItem: RowLayout {
                        spacing: Kirigami.Units.largeSpacing
                        Kirigami.Icon {
                            source: answerRow.modelData.action.type === "character" ? "" : (answerRow.modelData.icon || "formula-symbolic")
                            visible: answerRow.modelData.action.type !== "character"
                            implicitWidth: Kirigami.Units.iconSizes.medium
                            implicitHeight: implicitWidth
                        }
                        PlasmaComponents3.Label {
                            visible: answerRow.modelData.action.type === "character"
                            text: answerRow.modelData.action.target
                            font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.6
                            textFormat: Text.PlainText
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0
                            PlasmaComponents3.Label {
                                Layout.fillWidth: true
                                Layout.minimumWidth: 0
                                text: answerRow.modelData.title
                                font.pointSize: Kirigami.Theme.defaultFont.pointSize * (answerRow.index === 0 ? 1.35 : 1)
                                font.weight: Font.DemiBold
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                            }
                            PlasmaComponents3.Label {
                                Layout.fillWidth: true
                                Layout.minimumWidth: 0
                                // A character's own subtitle says Enter copies it; here Enter opens the Calculate page.
                                text: String(answerRow.modelData.subtitle || "").replace(/ · Enter copies it$/, "")
                                opacity: 0.7
                                font: Kirigami.Theme.smallFont
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                            }
                        }
                        PlasmaComponents3.Label {
                            objectName: "startAnswerHint"
                            text: answerRow.justCopied ? Messages.i18n("Copied") : Messages.i18n("Tap or click to copy")
                            opacity: answerRow.justCopied ? 1 : 0.6
                            font: Kirigami.Theme.smallFont
                        }
                    }
                }
            }

            // Applications whose name matches the typed text ("firef"), as "Find a file" lists them; a click starts one.
            PlasmaComponents3.Label {
                visible: panel.apps.length > 0
                Layout.topMargin: Kirigami.Units.smallSpacing
                text: Messages.i18n("Applications")
                opacity: 0.7
                font: Kirigami.Theme.smallFont
            }
            Repeater {
                model: panel.apps
                PlasmaComponents3.ItemDelegate {
                    id: appRow
                    required property var modelData
                    required property int index
                    objectName: "startApp-" + index
                    Layout.fillWidth: true
                    Accessible.name: Messages.i18n("Open %1", modelData.title)
                    onClicked: panel.appChosen(modelData)
                    background: Rectangle {
                        radius: Kirigami.Units.cornerRadius * 2
                        color: Qt.alpha(appRow.hovered || appRow.down ? panel.accent : Kirigami.Theme.textColor,
                                        appRow.down ? 0.16 : appRow.hovered ? 0.10 : 0.0)
                        border.color: appRow.visualFocus ? panel.accent : "transparent"
                    }
                    contentItem: RowLayout {
                        spacing: Kirigami.Units.largeSpacing
                        Kirigami.Icon {
                            source: appRow.modelData.icon || "application-x-executable"
                            implicitWidth: Kirigami.Units.iconSizes.medium
                            implicitHeight: implicitWidth
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0
                            PlasmaComponents3.Label {
                                Layout.fillWidth: true
                                Layout.minimumWidth: 0
                                text: appRow.modelData.title
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                            }
                            PlasmaComponents3.Label {
                                Layout.fillWidth: true
                                Layout.minimumWidth: 0
                                text: String(appRow.modelData.subtitle || "").replace(/^Application( · )?/, "")
                                visible: text.length > 0
                                opacity: 0.7
                                font: Kirigami.Theme.smallFont
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                            }
                        }
                    }
                }
            }
        }
    }
}
