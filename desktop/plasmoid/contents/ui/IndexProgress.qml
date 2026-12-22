/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "localPaths.js" as LocalPaths

/**
 * How the document index is doing, under Search my documents
 * (MeaningSearch.qml), from its status (`GET /search/meaning/setup`, kept
 * fresh by the owner while indexing; crates/daemon/src/session/meaning.rs
 * `Index`):
 *
 * - While indexing: a progress bar and "N of M documents" once the documents
 *   are counted (`total`, counted beside the indexing; until then the count so
 *   far), the time left (`eta_seconds`), the document being read (`current`),
 *   and a note when the indexer had to start again (`attempt`).
 * - When it failed: what went wrong, that what was indexed is kept, and two
 *   ways on: "Retry" continues from where it stopped (`retry`), "Start over"
 *   builds the index again from nothing (`startOver`). When Happy Bot will
 *   retry by itself it says when (`retry_in_minutes`).
 * - Otherwise the status message.
 * - Whenever it is not indexing, the documents left out, if any (`problems`):
 *   the first 50 that could not be read or that contain a saved credential.
 *   Every run tries them again. Files without text are not among them.
 *
 * It only shows the status and asks the owner to act; `busy` greys the buttons
 * while a request is under way.
 */
ColumnLayout {
    id: progress
    required property var info
    property bool busy: false
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    signal retry()
    signal startOver()

    readonly property string phase: info?.phase || "idle"
    readonly property bool running: ["indexing", "preparing"].includes(phase)
    readonly property int done: info?.indexed || 0
    readonly property var total: info?.total ?? null
    readonly property var problems: info?.problems || []
    spacing: Kirigami.Units.smallSpacing

    function count(value) {
        return Number(value).toLocaleString(Qt.locale(), "f", 0);
    }
    function timeLeft(seconds) {
        if (seconds < 90) return Messages.i18n("about a minute left");
        const minutes = Math.round(seconds / 60);
        if (minutes < 90) return Messages.i18n("about %1 minutes left", minutes);
        const hours = Math.floor(minutes / 60);
        const rest = Math.round((minutes - hours * 60) / 10) * 10;
        return rest ? Messages.i18n("about %1 h %2 min left", hours, rest) : Messages.i18n("about %1 h left", hours);
    }

    // Under way.
    ThemedControls.ProgressBar {
        objectName: "indexProgressBar"
        visible: progress.running
        Layout.fillWidth: true
        from: 0
        to: Math.max(1, progress.total || 1)
        // Read with `to`, so the value is set again once the total arrives (a bar clamps it to `to`).
        value: Math.min(progress.done, to)
        indeterminate: progress.phase === "preparing" || !progress.total
    }
    QQC2.Label {
        objectName: "indexProgressCount"
        visible: progress.running
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: progress.phase === "preparing" ? (progress.info?.message || Messages.i18n("Getting ready…"))
            : progress.total ? Messages.i18n("%1 of %2 documents", progress.count(progress.done), progress.count(progress.total))
                + (progress.info?.eta_seconds !== undefined ? " · " + progress.timeLeft(progress.info.eta_seconds) : "")
            : Messages.i18n("%1 documents so far (counting the rest…)", progress.count(progress.done))
    }
    QQC2.Label {
        objectName: "indexProgressCurrent"
        visible: progress.running && !!progress.info?.current
        Layout.fillWidth: true
        elide: Text.ElideMiddle
        font: Kirigami.Theme.smallFont
        opacity: 0.75
        text: Messages.i18n("Reading %1", progress.info?.current || "")
    }
    QQC2.Label {
        visible: progress.running && (progress.info?.attempt || 1) > 1
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        color: Kirigami.Theme.neutralTextColor
        text: progress.info?.message || ""
    }
    QQC2.Label {
        visible: progress.running
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        text: Messages.i18n("The first time can take hours for a large home folder. It carries on when this window is closed, and if Happy Bot restarts it continues a couple of minutes later from where it was.")
    }

    // Failed: what happened and the ways on.
    Kirigami.InlineMessage {
        objectName: "indexFailed"
        visible: progress.phase === "failed"
        Layout.fillWidth: true
        type: Kirigami.MessageType.Error
        text: (progress.info?.message || Messages.i18n("Indexing stopped."))
            + "\n" + Messages.i18n("What was already indexed is kept: Retry continues from where it stopped. Start over builds the index again from nothing.")
            + (progress.info?.retry_in_minutes ? "\n" + Messages.i18n("Happy Bot will also try again by itself in about %1 minutes.", progress.info.retry_in_minutes) : "")
    }
    RowLayout {
        visible: progress.phase === "failed"
        spacing: Kirigami.Units.smallSpacing
        SetupButton {
            objectName: "retryIndexing"
            accent: progress.accent
            nativeLook: progress.nativeLook
            primary: true
            icon.name: "view-refresh"
            text: Messages.i18n("Retry")
            enabled: !progress.busy
            onClicked: progress.retry()
        }
        ThemedControls.Button {
            objectName: "startIndexOver"
            icon.name: "edit-clear-history"
            text: Messages.i18n("Start over")
            enabled: !progress.busy
            onClicked: progress.startOver()
        }
    }

    // Otherwise: how it stands.
    QQC2.Label {
        objectName: "indexStatus"
        visible: !progress.running && progress.phase !== "failed" && !!progress.info?.message
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: (progress.info?.message || "")
            + (progress.phase === "ready" && progress.done ? "  " + Messages.i18n("%1 documents.", progress.count(progress.done)) : "")
    }
    QQC2.Label {
        objectName: "indexProblems"
        visible: progress.problems.length > 0 && !progress.running
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.75
        text: Messages.i18n("Left out because they contain a saved key or password, or could not be read (tried again each time): %1",
                   progress.problems.map(path => LocalPaths.name(path)).join(", "))
    }
}
