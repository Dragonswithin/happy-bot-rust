/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import QtQuick.Dialogs as Dialogs
import org.kde.kirigami as Kirigami
import "localPaths.js" as LocalPaths

/**
 * Where the large downloads go (src/happy_bot/download_storage.py): the offline
 * library's archives and the local chat engine with its models. One line,
 * "Saves to … · N GB free · Change…", beside the big Download buttons on the
 * setup wizard's Offline library step (OfflineLibrarySetup.qml) and Chat step
 * (SetupModels.qml); the folder is chosen only there.
 *
 * It reads the folder in use, its free space and what it already holds from
 * `GET /storage`. "Change…" opens a folder chooser; the folder picked is
 * checked first (`POST /storage/check`), which refuses a sync folder or one
 * Happy Bot cannot write and warns about a removable or network drive, and
 * only "Use this folder" changes it (`POST /storage`). What is already
 * downloaded then moves there in the daemon's background: a progress bar and
 * Stop show here, refreshed each second until the move ends, and `moved`
 * tells the owner to read its settings and free space again. "Use Happy Bot's
 * own folder" (shown once another folder is in use) goes back to the default. Sizes are in GB (10⁹ bytes).
 * `page` is the owner's DaemonSettings.qml store, whose client makes the
 * requests; nothing here saves settings itself.
 */
ColumnLayout {
    id: storage
    required property var page
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    signal moved()
    property string kind: "large_downloads"
    property bool recommendSsd: false
    property var driveRows: []
    property bool checkingDrives: false
    function checkDrives() {
        if (checkingDrives) return;
        pending = null;
        checkingDrives = true;
        driveRows = [];
        failure = "";
        page.client.request("POST", "/storage/ssds", {}, data => {
            storage.checkingDrives = false;
            storage.driveRows = data.drives || [];
        }, data => {
            storage.checkingDrives = false;
            storage.failure = data.error || Messages.i18n("Could not test the SSDs.");
        });
    }

    property var info: null  // GET /storage
    property bool changing: false
    property var pending: null  // a folder checked and waiting for "Use this folder"
    property string failure: ""
    property string dismissed: ""  // the move result the user closed
    readonly property var move: info?.move || ({state: "idle"})
    readonly property bool moving: move.state === "moving"
    readonly property string shownFolder: info ? (info.paths?.join("\n") || info.folder || info.default_folder || "") : ""
    readonly property string result: ["done", "failed"].includes(move.state) ? (move.message || "") : ""
    spacing: Kirigami.Units.smallSpacing

    function gigabytes(bytes) {
        return Math.max(0.1, Math.round((bytes || 0) / 1e8) / 10);
    }
    function refresh() {
        page.client.request("GET", kind === "large_downloads" ? "/storage" : "/storage?kind=" + kind, null, data => {
            const wasMoving = storage.moving;
            storage.info = data;
            if (wasMoving && data.move?.state !== "moving") {
                storage.page.reload();
                storage.moved();
                if (storage.recommendSsd) storage.checkDrives();
            }
        }, data => { storage.failure = data.error || Messages.i18n("Could not read where downloads are saved."); });
    }
    function check(path, driveName = "") {
        changing = true;
        failure = "";
        pending = null;
        page.client.request("POST", "/storage/check", {folder: path, kind: kind}, data => {
            storage.changing = false;
            if (data.ok) storage.pending = Object.assign({}, data, {driveName: driveName});
            else storage.failure = data.problem || Messages.i18n("That folder cannot be used.");
        }, data => { storage.changing = false; storage.failure = data.error || Messages.i18n("That folder cannot be used."); });
    }
    function use(path) {
        changing = true;
        pending = null;
        failure = "";
        dismissed = "";
        page.client.request("POST", "/storage", {folder: path, kind: kind}, data => {
            storage.changing = false;
            storage.info = Object.assign({}, storage.info, {move: data.move});
            if (data.move?.state !== "moving") {
                storage.refresh();
                if (data.move?.state === "done") {
                    storage.page.reload();
                    storage.moved();
                    if (storage.recommendSsd) storage.checkDrives();
                }
            }
        }, data => { storage.changing = false; storage.failure = data.error || Messages.i18n("The folder could not be changed."); });
    }
    Component.onCompleted: {
        refresh();
        if (recommendSsd) checkDrives();
    }

    Timer {
        interval: 1000
        repeat: true
        running: storage.moving && storage.visible
        onTriggered: storage.refresh()
    }

    Dialogs.FolderDialog {
        // A chooser is an ordinary window: belong to Happy Bot's own window, and let it step below
        // the chooser while open (PositionedWindow.qml). Not set by default for a dialog inside an item.
        parentWindow: storage.Window.window
        onVisibleChanged: parentWindow?.chooserVisible?.(visible)
        id: picker
        title: Messages.i18n("Choose a storage folder")
        onAccepted: storage.check(LocalPaths.path(selectedFolder))
    }

    ColumnLayout {
        visible: !!storage.info && !storage.pending
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            font.weight: Font.DemiBold
            text: storage.info?.readonly ? Messages.i18n("System-managed location") : Messages.i18n("Current save location")
        }
        QQC2.Label {
            objectName: "downloadFolderLine"
            Layout.fillWidth: true
            wrapMode: Text.WrapAnywhere
            textFormat: Text.PlainText
            text: storage.shownFolder
        }
        QQC2.Label {
            visible: !storage.info?.readonly && !storage.recommendSsd && storage.info?.free !== undefined
            text: Messages.i18n("%1 GB free", storage.gigabytes(storage.info?.free))
        }
        QQC2.Label {
            Layout.fillWidth: true
            visible: !storage.pending && !storage.info?.readonly && !!storage.info?.folder && !!storage.info?.recommended_paths?.length
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: Messages.i18n("Default folder: %1", (storage.info?.recommended_paths || []).join(", "))
        }
        Flow {
            visible: !storage.info?.readonly
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing
            ThemedControls.Button {
                objectName: "changeDownloadFolder"
                text: Messages.i18n("Choose folder…")
                enabled: !storage.moving && !storage.changing
                onClicked: picker.open()
            }
            ThemedControls.Button {
                objectName: "defaultDownloadFolder"
                visible: !!storage.info?.folder
                text: Messages.i18n("Restore default folder")
                enabled: !storage.moving && !storage.changing
                onClicked: storage.check("")
            }
        }
    }
    Kirigami.Separator {
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.smallSpacing
        Layout.bottomMargin: Kirigami.Units.smallSpacing
        visible: storage.recommendSsd && !!storage.info && !storage.pending
    }
    QQC2.Label {
        objectName: "chatDownloadSpaceEstimate"
        visible: !storage.pending && storage.recommendSsd
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Allow a few GB for a small chat download or 10–40 GB for a larger one. The largest can exceed 100 GB each. You can change this folder later in Chat setup.")
    }
    QQC2.Label {
        visible: !storage.pending && storage.recommendSsd
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: storage.checkingDrives ? Messages.i18n("Testing small random reads on your SSDs…")
            : storage.driveRows.some(row => row.recommended) ? Messages.i18n("Available SSDs")
            : storage.driveRows.length ? Messages.i18n("No SSD returned a read speed.")
            : Messages.i18n("No SSD results available.")
    }
    ThemedControls.Button {
        visible: !storage.pending && storage.recommendSsd && !storage.checkingDrives && !storage.driveRows.some(row => row.mbps)
        text: Messages.i18n("Retry SSD check")
        onClicked: storage.checkDrives()
    }
    Repeater {
        model: storage.driveRows
        delegate: QQC2.Control {
            id: drive
            required property var modelData
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            visible: !storage.pending
            padding: Kirigami.Units.largeSpacing
            background: PopupControlBackground {
                nativeLook: storage.nativeLook
                accent: storage.accent
                emphasized: !!drive.modelData.recommended
            }
            contentItem: ColumnLayout {
                spacing: Kirigami.Units.smallSpacing
                RowLayout {
                    Layout.fillWidth: true
                    Kirigami.Icon {
                        source: "drive-harddisk-symbolic"
                        implicitWidth: Kirigami.Units.iconSizes.smallMedium
                        implicitHeight: implicitWidth
                        Accessible.ignored: true
                    }
                    QQC2.Label {
                        Layout.fillWidth: true
                        font.weight: Font.DemiBold
                        wrapMode: Text.Wrap
                        textFormat: Text.PlainText
                        text: drive.modelData.name
                    }
                }
                QQC2.Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: drive.modelData.current && drive.modelData.recommended ? Messages.i18n("Current drive · Fastest tested SSD")
                        : drive.modelData.current ? Messages.i18n("Current drive") : Messages.i18n("Recommended · Fastest tested SSD")
                    visible: !!drive.modelData.current || !!drive.modelData.recommended
                }
                QQC2.Label {
                    visible: !!drive.modelData.mount
                    Layout.fillWidth: true
                    wrapMode: Text.WrapAnywhere
                    textFormat: Text.PlainText
                    text: drive.modelData.mount || ""
                }
                GridLayout {
                    Layout.fillWidth: true
                    columns: 2
                    columnSpacing: Kirigami.Units.largeSpacing
                    Repeater {
                        model: [
                            {label:Messages.i18n("Random read"), value:drive.modelData.mbps ? Messages.i18n("%1 MB/s", drive.modelData.mbps) : ""},
                            {label:Messages.i18n("Free space"), value:drive.modelData.free !== undefined ? Messages.i18n("%1 GB", storage.gigabytes(drive.modelData.free)) : ""}
                        ]
                        delegate: ColumnLayout {
                            id: metric
                            required property var modelData
                            visible: !!modelData.value
                            Layout.fillWidth: true
                            spacing: 0
                            QQC2.Label { text: metric.modelData.label; font: Kirigami.Theme.smallFont }
                            QQC2.Label { text: metric.modelData.value; font.weight: Font.DemiBold }
                        }
                    }
                }
                QQC2.Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    visible: !!drive.modelData.problem
                    text: drive.modelData.problem || ""
                }
                ThemedControls.Button {
                    id: selectDrive
                    visible: !!drive.modelData.mbps && !drive.modelData.current
                    enabled: !storage.moving && !storage.changing
                    Layout.maximumWidth: drive.availableWidth
                    text: Messages.i18n("Select %1", drive.modelData.name)
                    contentItem: QQC2.Label {
                        text: selectDrive.text
                        font: selectDrive.font
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                    }
                    Accessible.name: Messages.i18n("Select %1 at %2", drive.modelData.name, drive.modelData.mount || "")
                    onClicked: storage.check(drive.modelData.folder, drive.modelData.name)
                }
            }
        }
    }
    QQC2.Label {
        visible: !!storage.info?.warning
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        color: Kirigami.Theme.neutralTextColor
        text: storage.info?.warning || ""
    }

    QQC2.Label {
        Layout.fillWidth: true
        visible: storage.info?.scheduled != null
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        text: storage.info?.error || Messages.i18n("At the next Happy Bot startup, move to %1.", storage.info?.scheduled || storage.info?.default_folder || "")
    }
    ThemedControls.Button {
        visible: storage.info?.scheduled != null
        text: Messages.i18n("Cancel scheduled move")
        onClicked: storage.use(storage.info.folder || "")
    }
    // A folder picked and checked, waiting for the user's yes.
    ColumnLayout {
        objectName: "downloadFolderConfirm"
        visible: !!storage.pending
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            Layout.fillWidth: true
            visible: !!storage.pending?.driveName
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            font.weight: Font.DemiBold
            text: Messages.i18n("Selected drive: %1", storage.pending?.driveName || "")
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font.weight: Font.DemiBold
            text: Messages.i18n("Use %1 for these files? %2 GB free there.",
                       storage.pending?.folder || storage.info?.default_folder || "", storage.gigabytes(storage.pending?.free))
        }
        QQC2.Label {
            visible: !!storage.pending?.warning
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Kirigami.Theme.neutralTextColor
            text: storage.pending?.warning || ""
        }
        QQC2.Label {
            visible: storage.info?.on_startup === true || (storage.info?.used_bytes || 0) > 0
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            text: storage.info?.on_startup ? Messages.i18n("Happy Bot will move this feature’s files before it starts next time.")
                : Messages.i18n("Existing files for this location (%1 GB) move there. On another drive this copies it, which can take a while.",
                       storage.gigabytes(storage.info?.used_bytes))
        }
        RowLayout {
            SetupButton {
                objectName: "useDownloadFolder"
                accent: storage.accent
                nativeLook: storage.nativeLook
                primary: true
                text: Messages.i18n("Use this folder")
                onClicked: storage.use(storage.pending.folder)
            }
            ThemedControls.Button {
                text: Messages.i18n("Cancel")
                onClicked: storage.pending = null
            }
        }
    }

    // A move under way.
    RowLayout {
        visible: storage.moving
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        ThemedControls.ProgressBar {
            Layout.fillWidth: true
            from: 0
            to: Math.max(1, storage.move.total_bytes || 1)
            value: storage.move.done_bytes || 0
            indeterminate: !(storage.move.total_bytes > 0)
        }
        ThemedControls.Button {
            text: Messages.i18n("Stop")
            icon.name: "media-playback-stop"
            onClicked: storage.page.client.request("POST", "/storage/cancel", {}, data => { storage.info = data; }, () => {})
        }
    }
    QQC2.Label {
        visible: storage.moving
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        text: Messages.i18n("Moving %1 of %2 GB. It carries on if you close this window.",
                   storage.gigabytes(storage.move.done_bytes), storage.gigabytes(storage.move.total_bytes))
    }

    ClosableMessage {
        objectName: "downloadFolderResult"
        Layout.fillWidth: true
        message: storage.result !== storage.dismissed ? storage.result : ""
        type: storage.move.state === "failed" ? Kirigami.MessageType.Error : Kirigami.MessageType.Positive
        onDismissed: storage.dismissed = storage.result
    }
    ClosableMessage {
        objectName: "downloadFolderProblem"
        Layout.fillWidth: true
        message: storage.failure
        type: Kirigami.MessageType.Error
        onDismissed: storage.failure = ""
    }
}
