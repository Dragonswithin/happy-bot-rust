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
 * The offline library's download queue as OfflineLibrarySetup.qml shows it:
 * a progress bar with Stop while archives download, and how the last queue
 * ended.
 *
 * `download` is the `download` part of `GET /library`
 * (src/happy_bot/offline_downloads.py): its `state`, the archive's `title`,
 * where it is in the queue (`index` of `count`) and the bytes done. While it
 * is downloading or being checked the bar and a line of text follow it, and
 * Stop emits `stopRequested`. A queue that finished or failed shows its
 * message in a banner that can be closed: closing emits
 * `resultDismissed(result)`, and the owner hands that back as
 * `dismissedResult` so the same message stays closed. A queue the user
 * stopped shows nothing. It takes no space while there is nothing to show,
 * keeps no state of its own, and its sizes are GB of 1024³ bytes, as Kiwix
 * lists them.
 */
ColumnLayout {
    id: progress

    required property var download
    property string dismissedResult: ""
    signal stopRequested()
    signal resultDismissed(string result)

    readonly property bool active: download.state === "checking_mirrors" || download.state === "downloading" || download.state === "verifying"
    readonly property bool ended: download.state === "done" || download.state === "failed"

    function sizeText(bytes) {
        const mb = bytes / 1024 ** 2;
        return mb >= 1024 ? Messages.i18n("%1 GB", Math.round(mb / 1024 * 10) / 10) : Messages.i18n("%1 MB", Math.round(mb));
    }

    visible: active || ended
    spacing: Kirigami.Units.smallSpacing

    RowLayout {
        visible: progress.active
        spacing: Kirigami.Units.smallSpacing

        ThemedControls.ProgressBar {
            Layout.fillWidth: true
            from: 0
            to: Math.max(1, progress.download.total_bytes || 1)
            value: progress.download.done_bytes || 0
            indeterminate: progress.download.state === "checking_mirrors" || !(progress.download.total_bytes > 0)
        }

        ThemedControls.Button {
            objectName: "stopLibraryDownload"
            text: Messages.i18n("Stop")
            icon.name: "media-playback-stop"
            onClicked: progress.stopRequested()
        }
    }

    QQC2.Label {
        objectName: "libraryDownloadProgress"
        visible: progress.active
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        text: {
            const which = progress.download.count > 1
                ? Messages.i18n("%1 (%2 of %3)", progress.download.title, progress.download.index, progress.download.count)
                : (progress.download.title || "");
            if (progress.download.state === "checking_mirrors")
                return Messages.i18n("Checking download mirror speeds for %1…", which);
            return progress.download.state === "verifying"
                ? Messages.i18n("Checking %1…", which)
                : progress.download.total_bytes > 0
                    ? Messages.i18n("Downloading %1: %2 of %3. It carries on if you close this window.", which,
                           progress.sizeText(progress.download.done_bytes || 0), progress.sizeText(progress.download.total_bytes))
                    : Messages.i18n("Downloading %1… It carries on if you close this window.", which);
        }
    }

    // A stopped download says nothing (the user stopped it); a finished or failed one can be closed.
    ClosableMessage {
        objectName: "libraryDownloadResult"
        Layout.fillWidth: true
        readonly property string result: progress.ended ? (progress.download.message || "") : ""
        message: result !== progress.dismissedResult ? result : ""
        type: progress.download.state === "failed" ? Kirigami.MessageType.Warning : Kirigami.MessageType.Positive
        onDismissed: progress.resultDismissed(result)
    }
}
