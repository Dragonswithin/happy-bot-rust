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
 * The offline library's "Updates" group in OfflineLibrarySetup.qml: one
 * place to switch the monthly check on or off, with the automatic download
 * under it, and to check now.
 *
 * It shows what `info` (`GET /library`) says and asks its owner to act:
 * `scheduleRequested(enabled, download)` for the two boxes (`POST
 * /library/auto-update`) and `checkRequested(download)` for "Check now" and
 * "Download updates" (`POST /library/update-now`). `check` is the last
 * check's answer (`{available: [{title, bytes}], bytes}`), shown beside the
 * button until the owner clears it. When another program keeps every
 * archive up to date (`info.updated_elsewhere`), the boxes cannot be
 * switched on and the reason is shown. `busy` disables everything while a
 * request is out, `checking` relabels the button, and nothing can be
 * started while `downloading`. It keeps no state of its own.
 */
ColumnLayout {
    id: updates

    required property var info
    property var check: null
    property bool busy: false
    property bool checking: false
    property bool downloading: false
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    signal scheduleRequested(bool enabled, bool download)
    signal checkRequested(bool download)

    readonly property bool elsewhere: !!info.updated_elsewhere
    readonly property bool found: check !== null && (check.available || []).length > 0

    function gigabytes(bytes) {
        return Math.max(0.1, Math.round(bytes / 1024 / 1024 / 1024 * 10) / 10);
    }

    spacing: Kirigami.Units.smallSpacing

    Kirigami.Heading {
        level: 4
        text: Messages.i18n("Updates")
    }
    SetupCheckBox {
        objectName: "monthlyLibraryUpdates"
        text: Messages.i18n("Check for updates each month")
        checked: updates.info.auto_update === true
        enabled: (checked || !updates.elsewhere) && !updates.busy
        // A click sets `checked` itself; follow `info` again, so a refused change shows as it is.
        onToggled: {
            updates.scheduleRequested(checked, false);
            checked = Qt.binding(() => updates.info.auto_update === true);
        }
    }
    SetupCheckBox {
        objectName: "downloadLibraryMonthly"
        visible: updates.info.auto_update === true
        Layout.leftMargin: Kirigami.Units.gridUnit
        text: Messages.i18n("Download new editions automatically")
        checked: updates.info.download_monthly === true
        enabled: !updates.busy && !updates.elsewhere
        onToggled: {
            updates.scheduleRequested(true, checked);
            checked = Qt.binding(() => updates.info.download_monthly === true);
        }
    }
    QQC2.Label {
        visible: updates.info.auto_update === true
        Layout.fillWidth: true
        Layout.leftMargin: Kirigami.Units.gridUnit
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: updates.info.schedule_error || (updates.info.download_monthly
            ? Messages.i18n("Happy Bot downloads and verifies newer editions automatically. Local only pauses online checks.")
            : Messages.i18n("Happy Bot will notify you when a newer edition is available. Local only pauses online checks."))
    }
    RowLayout {
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing

        ThemedControls.Button {
            objectName: "checkLibraryNow"
            text: updates.checking ? Messages.i18n("Checking…") : Messages.i18n("Check now")
            icon.name: "view-refresh"
            enabled: !updates.downloading && !updates.elsewhere && !updates.busy
            onClicked: updates.checkRequested(false)
        }
        QQC2.Label {
            objectName: "libraryCheckResult"
            visible: updates.check !== null
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: !updates.found ? Messages.i18n("Your offline library is up to date.")
                : Messages.i18n("Newer editions: %1 (%2 GB).", updates.check.available.map(item => item.title).join(", "),
                       updates.gigabytes(updates.check.bytes))
        }
    }
    SetupButton {
        objectName: "downloadLibraryUpdate"
        accent: updates.accent
        nativeLook: updates.nativeLook
        primary: true
        visible: updates.found
        text: Messages.i18n("Download updates")
        icon.name: "download"
        enabled: !updates.downloading && !updates.busy
        onClicked: updates.checkRequested(true)
    }
    QQC2.Label {
        visible: updates.elsewhere
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        text: updates.info.updated_elsewhere || ""
    }
}
