/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3

/**
 * One row of the conversation in ResultsView.qml, drawn according to its
 * `kind` (see AssistantSession.qml for the model's fields).
 *
 * Every row uses the same two columns: a narrow gutter for a small icon and
 * a text column, so all text in the conversation starts at one edge. Cards
 * draw their tint across both columns.
 *
 * - "user": the request, with a person icon, after a thin rule when it is
 *   not the first turn.
 * - "tool": one step the assistant took, small and grey, with a symbolic
 *   tick or warning in the gutter. While it runs, a small spinner takes the
 *   gutter, the line shows how long it has been running, and the latest
 *   output line it reported appears underneath in fixed-width text, so a
 *   long command visibly makes progress. A step whose result came with a
 *   card (`card`, the weather) shows it underneath, drawn by WeatherCard.qml (a route: RouteCard.qml);
 *   photos found in the user's Immich are drawn by PhotosCard.qml, and pictures
 *   Happy Bot made (`make_picture`) by PicturesCard.qml, and the wallpapers to choose
 *   from (`wallpaper_choices`) by WallpapersCard.qml.
 *   Answer buttons the assistant offered (`ask_user`, `suggest_next`: a card
 *   of kind "choices") replace the step line, drawn by ChoicesCard.qml; a
 *   click emits `choiceChosen(text)`, enabled only while `choicesEnabled`.
 * - "notice": a quiet step-like line ("Stopped.").
 * - "assistant": the answer in a tinted card, drawn by AnswerBody.qml
 *   (Markdown, code blocks each with their own Copy button, lists of files
 *   that open with a click), with a Copy button that puts the whole answer
 *   on the clipboard; links and opened files are passed out through
 *   `linkActivated`. Its gutter shows the robot mascot
 *   when `useRobotMascot` is set, and is empty otherwise.
 * - "approval": an action waiting for the user, in an attention-coloured
 *   card: "Allow this?", what will run in small fixed-width text, why it
 *   asks when that adds something, then Deny / Always this session / Allow.
 *   After an answer the buttons give way to a one-line outcome.
 * - "error" and "setup": a red or blue card with a short headline and, for
 *   errors, the technical detail underneath; setup adds Open settings.
 * - "restart": Happy Bot's own local model got stuck (the daemon's error
 *   code `local_engine_stuck`). A red card with the daemon's sentence, the
 *   engine's own words underneath (`detail`) and Restart local model, which
 *   emits `restartRequested`. Its `stage` follows the restart the session
 *   runs: "restarting", then "restarted" (the button goes, the card says to
 *   send the request again) or "failed" (why, from `progress`; the button
 *   stays, to try again).
 *
 * Actions are reported through signals; the entry holds no state.
 */
Item {
    id: entry

    required property int index
    required property string kind
    required property string text
    required property string stage
    required property string callId
    required property string approvalId
    required property string detail
    required property bool canRemember
    required property real started
    required property string progress
    required property string card
    // Answer buttons are clickable only while the assistant is not working (set by ResultsView.qml).
    property string matchError: ""
    property var client: null
    property bool choicesEnabled: true
    readonly property var cardData: {
        try {
            return card ? JSON.parse(card) : null;
        } catch (error) {
            return null;
        }
    }
    readonly property bool hasChoices: kind === "tool" && cardData !== null && cardData.kind === "choices"
    property bool useRobotMascot: false
    property string robotStyle: "pip"
    readonly property color accent: Look.assistantAccent(useRobotMascot, robotStyle, Kirigami.Theme.highlightColor)
    readonly property bool running: kind === "tool" && stage === "running"
    property real now: Date.now()

    readonly property int gutter: Kirigami.Units.iconSizes.small + Kirigami.Units.largeSpacing
    readonly property bool isCard: kind === "assistant" || kind === "approval" || kind === "error" || kind === "setup"
        || kind === "restart"
    readonly property color cardColor: kind === "approval" ? Kirigami.Theme.neutralTextColor
        : kind === "error" || kind === "restart" ? Kirigami.Theme.negativeTextColor
        : kind === "setup" ? entry.accent
        : Kirigami.Theme.textColor
    // Error messages from the daemon are one line; a known prefix becomes a
    // short headline and the rest the detail.
    readonly property var errorParts: {
        const unreachable = text.match(/^Could not reach the model at (\S+): (.*)$/);
        if (unreachable) {
            return [Messages.i18n("Can't reach the AI model"), unreachable[1] + " — " + unreachable[2]];
        }
        const split = text.indexOf(": ");
        return split > 0 && split < 80 ? [text.substring(0, split), text.substring(split + 2)] : [text, ""];
    }

    signal linkActivated(string link)
    signal choiceChosen(string text)
    signal approvalAnswered(string approvalId, string decision, bool remember)
    signal settingsRequested()
    signal restartRequested()

    implicitHeight: layout.implicitHeight

    function elapsed() {
        const seconds = Math.max(0, Math.floor((entry.now - entry.started) / 1000));
        const minutes = Math.floor(seconds / 60);
        return minutes + ":" + String(seconds % 60).padStart(2, "0");
    }

    Timer {
        interval: 1000
        repeat: true
        running: entry.running
        triggeredOnStart: true
        onTriggered: entry.now = Date.now()
    }

    ColumnLayout {
        id: layout
        width: parent.width
        spacing: 0

        Kirigami.Separator {
            Layout.fillWidth: true
            Layout.topMargin: Kirigami.Units.smallSpacing
            Layout.bottomMargin: Kirigami.Units.largeSpacing
            visible: entry.kind === "user" && entry.index > 0
            opacity: 0.5
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.topMargin: entry.isCard ? Kirigami.Units.smallSpacing / 2 : 0
            implicitHeight: row.implicitHeight + (entry.isCard ? Kirigami.Units.largeSpacing * 2 : 0)
            radius: Kirigami.Units.cornerRadius * 2
            color: entry.isCard
                ? Qt.alpha(entry.cardColor, entry.kind === "assistant" ? 0.05 : entry.kind === "approval" && entry.stage === "waiting" ? 0.12 : 0.08)
                : "transparent"
            border.width: entry.isCard ? 1 : 0
            border.color: Qt.alpha(entry.cardColor, entry.kind === "assistant" ? 0.08
                : entry.kind === "approval" && entry.stage === "waiting" ? 0.7 : 0.35)

            RowLayout {
                id: row

                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.topMargin: entry.isCard ? Kirigami.Units.largeSpacing : 0
                anchors.rightMargin: entry.isCard ? Kirigami.Units.largeSpacing : 0
                spacing: 0

                // Gutter: one small icon, centred, the same width for every row.
                Item {
                    Layout.preferredWidth: entry.gutter
                    Layout.alignment: Qt.AlignTop
                    implicitHeight: Kirigami.Units.iconSizes.small

                    ThemedControls.BusyIndicator {
                        anchors.centerIn: parent
                        width: Kirigami.Units.iconSizes.small
                        height: width
                        running: entry.running
                        visible: running
                    }

                    Kirigami.Icon {
                        anchors.centerIn: parent
                        visible: !entry.running
                        width: Kirigami.Units.iconSizes.small
                        height: width
                        isMask: entry.kind === "tool" || entry.kind === "notice"
                        color: entry.kind === "tool" && entry.stage === "failed" ? Kirigami.Theme.neutralTextColor
                            : Kirigami.Theme.disabledTextColor
                        opacity: entry.kind === "user" ? 0.7 : entry.kind === "notice" ? 0.5 : 1
                        source: {
                            switch (entry.kind) {
                            case "user": return "im-user";
                            case "assistant": return entry.useRobotMascot ? Look.robotImage(entry.robotStyle) : "";
                            case "tool": return entry.hasChoices ? (entry.cardData.follow_up ? "go-next" : "dialog-question")
                                : entry.stage === "failed" ? "dialog-warning"
                                : entry.stage === "ok" ? "checkmark" : "chronometer";
                            case "notice": return "media-playback-stop-symbolic";
                            case "approval": return "dialog-warning";
                            case "error": return "dialog-error";
                            case "restart": return "dialog-error";
                            case "setup": return "configure";
                            default: return "";
                            }
                        }
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing / 2

                    // user request
                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: entry.kind === "user"
                        text: entry.text
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        font.weight: Font.DemiBold
                    }

                    // a step, or a notice (not for answer buttons: the card says it all)
                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: (entry.kind === "tool" || entry.kind === "notice") && !entry.hasChoices
                        text: entry.kind === "tool" && entry.stage === "failed" ? Messages.i18n("%1 — failed", entry.text)
                            : entry.running ? Messages.i18n("%1 · %2", entry.text, entry.elapsed())
                            : entry.text
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        font: Kirigami.Theme.smallFont
                        opacity: entry.running ? 0.9 : 0.7
                    }

                    PlasmaComponents3.Label {
                        objectName: "toolResultSummary"
                        Layout.fillWidth: true
                        visible: entry.kind === "tool" && (entry.stage === "ok" || entry.stage === "failed") && entry.detail.length > 0
                        text: entry.detail
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        font: Kirigami.Theme.smallFont
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: entry.running && entry.progress.length > 0
                        text: entry.progress
                        textFormat: Text.PlainText
                        elide: Text.ElideMiddle
                        font.family: Kirigami.Theme.fixedWidthFont.family
                        font.pointSize: Kirigami.Theme.smallFont.pointSize
                        opacity: 0.6
                    }

                    // a card the tool's result came with (WeatherCard.qml)
                    Loader {
                        Layout.fillWidth: true
                        Layout.topMargin: Kirigami.Units.smallSpacing
                        active: entry.kind === "tool" && entry.cardData !== null && entry.cardData.kind === "weather"
                        visible: active
                        sourceComponent: WeatherCard {
                            weather: entry.cardData
                        }
                    }

                    // a route from the directions tool (RouteCard.qml)
                    Loader {
                        objectName: "routeCardLoader"
                        Layout.fillWidth: true
                        Layout.topMargin: Kirigami.Units.smallSpacing
                        active: entry.kind === "tool" && entry.cardData !== null && entry.cardData.kind === "route"
                        visible: active
                        sourceComponent: RouteCard {
                            route: entry.cardData
                            nativeLook: !entry.useRobotMascot
                            accent: entry.accent
                        }
                    }

                    // photos found in the user's Immich (PhotosCard.qml)
                    Loader {
                        objectName: "photosCardLoader"
                        Layout.fillWidth: true
                        Layout.topMargin: Kirigami.Units.smallSpacing
                        active: entry.kind === "tool" && entry.cardData !== null && entry.cardData.kind === "photos"
                        visible: active
                        sourceComponent: PhotosCard {
                            photos: entry.cardData.photos || []
                            nativeLook: !entry.useRobotMascot
                            accent: entry.accent
                        }
                    }

                    // the wallpaper picker (WallpapersCard.qml)
                    Loader {
                        objectName: "wallpapersCardLoader"
                        Layout.fillWidth: true
                        Layout.topMargin: Kirigami.Units.smallSpacing
                        active: entry.kind === "tool" && entry.cardData !== null && entry.cardData.kind === "wallpapers"
                        visible: active
                        sourceComponent: WallpapersCard {
                            wallpapers: entry.cardData.wallpapers || []
                            client: entry.client
                            nativeLook: !entry.useRobotMascot
                            accent: entry.accent
                        }
                    }

                    // pictures Happy Bot made (PicturesCard.qml)
                    Loader {
                        objectName: "picturesCardLoader"
                        Layout.fillWidth: true
                        Layout.topMargin: Kirigami.Units.smallSpacing
                        active: entry.kind === "tool" && entry.cardData !== null && entry.cardData.kind === "pictures"
                        visible: active
                        sourceComponent: PicturesCard {
                            pictures: entry.cardData.pictures || []
                            client: entry.client
                            nativeLook: !entry.useRobotMascot
                            accent: entry.accent
                        }
                    }

                    Repeater {
                        model: entry.cardData?.kind === "project_matches" ? entry.cardData.matches : []
                        delegate: ThemedControls.ToolButton {
                            id: matchButton
                            required property var modelData
                            Layout.fillWidth: true
                            // The path shown (shortened), not only in a hover tooltip (roadmap Phase 27).
                            text: Look.shortPath(modelData.path) + ":" + modelData.line + "  " + modelData.text
                            onClicked: entry.client.request("POST", "/project/open",
                                {path: modelData.path, line: modelData.line}, () => {}, data => entry.matchError = data.error)
                        }
                    }
                    PlasmaComponents3.Label {
                        visible: !!entry.matchError
                        text: entry.matchError
                        wrapMode: Text.Wrap
                    }

                    Repeater {
                        model: entry.cardData?.kind === "web_sources" ? entry.cardData.links : []
                        delegate: Kirigami.LinkButton {
                            normalColor: entry.useRobotMascot ? Qt.tint(Kirigami.Theme.textColor, Qt.alpha(entry.accent, 0.65))
                                                             : Kirigami.Theme.linkColor
                            required property var modelData
                            Layout.maximumWidth: entry.width - entry.gutter
                            Layout.minimumHeight: Look.touchTarget  // a fingertip tall, the text centred in it
                            verticalAlignment: Text.AlignVCenter
                            elide: Text.ElideRight
                            text: modelData.title || modelData.url
                            onClicked: entry.linkActivated(modelData.url)
                        }
                    }

                    // answer buttons the assistant offered (ChoicesCard.qml); a click is the user's next message
                    Loader {
                        Layout.fillWidth: true
                        active: entry.hasChoices
                        visible: active
                        sourceComponent: ChoicesCard {
                            choices: entry.cardData
                            enabled: entry.choicesEnabled
                            onChosen: text => entry.choiceChosen(text)
                        }
                    }

                    // the answer: Markdown, code blocks with Copy, file lists that open
                    AnswerBody {
                        accent: entry.accent
                        id: answerText
                        Layout.fillWidth: true
                        visible: entry.kind === "assistant"
                        text: entry.kind === "assistant" ? entry.text : ""
                        userRequest: {
                            if (!/<(?:answer|response)>/i.test(text) || !entry.client?.entries) return "";
                            for (let i = entry.index - 1; i >= 0; --i) {
                                const row = entry.client.entries.get(i);
                                if (row?.kind === "user") return row.text;
                            }
                            return "";
                        }
                        onLinkActivated: link => entry.linkActivated(link)
                    }

                    RowLayout {
                        Layout.alignment: Qt.AlignRight
                        visible: entry.kind === "assistant" && entry.text.length > 0

                        ReadAloudButton {
                            objectName: "replyReader"
                            client: entry.client
                            passage: answerText.presentation.speech
                            visible: entry.choicesEnabled || !!job || pending
                        }
                        ThemedControls.ToolButton {
                            icon.name: "edit-copy"
                            text: Messages.i18n("Copy answer")
                            display: PlasmaComponents3.AbstractButton.IconOnly
                            AssistantToolTip {
                                accent: entry.accent
                                text: parent.text
                                visible: parent.hovered
                            }
                            onClicked: answerText.copyAll()
                        }
                    }

                    // approval
                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: entry.kind === "approval"
                        text: Messages.i18n("Allow this?")
                        font.weight: Font.Bold
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: entry.kind === "approval"
                        text: entry.text
                        textFormat: Text.PlainText
                        wrapMode: Text.WrapAnywhere
                        maximumLineCount: 6
                        elide: Text.ElideRight
                        font.family: Kirigami.Theme.fixedWidthFont.family
                        font.pointSize: Kirigami.Theme.smallFont.pointSize
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        // Shown only when the reason says more than the action itself.
                        visible: entry.kind === "approval" && entry.detail.length > 0
                            && entry.detail !== "moves it to the trash"
                        text: Messages.i18n("Asks because it %1", entry.detail)
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        font: Kirigami.Theme.smallFont
                        opacity: 0.75
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Layout.topMargin: Kirigami.Units.smallSpacing
                        visible: entry.kind === "approval" && entry.stage === "waiting"
                        spacing: Kirigami.Units.smallSpacing

                        Item {
                            Layout.fillWidth: true
                        }

                        ThemedControls.Button {
                            text: Messages.i18n("Deny")
                            icon.name: "dialog-cancel"
                            onClicked: entry.approvalAnswered(entry.approvalId, "deny", false)
                        }

                        ThemedControls.Button {
                            text: Messages.i18n("Always this session")
                            visible: entry.canRemember
                            onClicked: entry.approvalAnswered(entry.approvalId, "allow", true)
                        }

                        ThemedControls.Button {
                            text: Messages.i18n("Allow")
                            icon.name: "dialog-ok-apply"
                            onClicked: entry.approvalAnswered(entry.approvalId, "allow", false)
                        }
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: entry.kind === "approval" && entry.stage !== "waiting"
                        text: entry.stage === "allow" ? Messages.i18n("Allowed")
                            : entry.stage === "deny" ? Messages.i18n("Declined — not run")
                            : entry.stage === "timeout" ? Messages.i18n("Not answered in time — not run")
                            : Messages.i18n("Cancelled — not run")
                        font: Kirigami.Theme.smallFont
                        opacity: 0.75
                    }

                    // error and setup
                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: entry.kind === "error"
                        text: entry.errorParts[0]
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        font.weight: Font.DemiBold
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: entry.kind === "error" && entry.errorParts[1].length > 0
                        text: entry.errorParts[1]
                        textFormat: Text.PlainText
                        wrapMode: Text.WrapAnywhere
                        font: Kirigami.Theme.smallFont
                        opacity: 0.75
                    }

                    // restart
                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: entry.kind === "restart"
                        text: entry.text
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        font.weight: Font.DemiBold
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: entry.kind === "restart" && entry.detail.length > 0
                        text: entry.detail
                        textFormat: Text.PlainText
                        wrapMode: Text.WrapAnywhere
                        font: Kirigami.Theme.smallFont
                        opacity: 0.75
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        visible: entry.kind === "restart"
                        spacing: Kirigami.Units.largeSpacing

                        PlasmaComponents3.Label {
                            objectName: "restartOutcome"
                            Layout.fillWidth: true
                            visible: text.length > 0
                            text: entry.stage === "restarting" ? Messages.i18n("Restarting the local model…")
                                : entry.stage === "restarted" ? Messages.i18n("Restarted. Send your request again.")
                                : entry.stage === "failed" ? entry.progress
                                : ""
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                        }

                        ThemedControls.Button {
                            objectName: "restartLocalModel"
                            visible: entry.stage !== "restarted"
                            enabled: entry.stage !== "restarting"
                            text: Messages.i18n("Restart local model")
                            icon.name: "view-refresh"
                            onClicked: entry.restartRequested()
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        visible: entry.kind === "setup"
                        spacing: Kirigami.Units.largeSpacing

                        PlasmaComponents3.Label {
                            Layout.fillWidth: true
                            text: entry.text
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                        }

                        ThemedControls.Button {
                            text: Messages.i18n("Open settings")
                            icon.name: "configure"
                            onClicked: entry.settingsRequested()
                        }
                    }
                }
            }
        }

        Item {
            // Breathing room under a card before the next row.
            Layout.preferredHeight: entry.isCard ? Kirigami.Units.smallSpacing / 2 : 0
        }
    }
}
