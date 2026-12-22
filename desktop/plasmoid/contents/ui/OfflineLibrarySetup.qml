/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import QtQuick.Dialogs as Dialogs

import org.kde.kirigami as Kirigami
import "localPaths.js" as LocalPaths

/**
 * The setup wizard's Offline library step (FirstRunSetup.qml) and the web
 * finder's guide to it (FinderSetup.qml): keep reference sites on this
 * computer (Wikipedia, a dictionary, the distribution's wiki, question and
 * answer sites, programming documentation), read in Happy Bot's web finder
 * and by the AI without the internet.
 *
 * It shows what is in use (`GET /library`: each archive with its edition,
 * size, build and folder, and "Stop using", `POST /library/remove`) or that
 * nothing is, and the choices (`POST /library/choices`,
 * src/happy_bot/offline_setup.py): folders of archives already on this
 * computer with "Use these", then the list of archives to download
 * (OfflineArchiveChoices.qml), each described and marked when it is
 * recommended for this computer, with the language they are in.
 * "Download selected" sends the ticked ones (`POST /library/use` with
 * `books`); they download one after another in the daemon's background.
 * While they do, OfflineDownloadProgress.qml says which one of how many and
 * offers Stop, refreshed every `pollMs` (`POST /library/cancel` keeps what
 * was downloaded for next time, and a stopped download is not reported). A
 * finished or failed queue's message can be closed.
 *
 * Updates have one place: before anything is in use, the choices' "Check
 * for updates each month" box goes with the pick; afterwards the "Updates"
 * group (OfflineLibraryUpdates.qml) switches the monthly check and the
 * automatic download on or off and checks now, and whatever is added later
 * follows that setting (`newPickUpdates`). "Turn off" removes the reader and
 * keeps the archives (`POST /library/off`).
 *
 * The folder a download goes to, its free space and changing it are shown
 * above the downloads (DownloadFolder.qml); changing it reloads the choices.
 *
 * In the setup wizard (`guided`) the choices are the page itself: they load
 * when it opens, with no "Find archives and downloads…" button, and "Open an
 * existing archive…" comes last, for a `.zim` file the user already has.
 *
 * Every change is made by the daemon, which also changes the settings, so
 * after each one (and when a download finishes) the page's settings are read
 * again (`page.reload`); a later save from the page then cannot put old ones
 * back. `page` is the page's DaemonSettings.qml. `libraryReady` tells the
 * owner when the first archive came into use.
 */
ColumnLayout {
    id: library

    required property var page
    readonly property bool nativeLook: !(page.settings?.ui?.robot_mascot ?? true)
    readonly property color accent: Look.assistantAccent(!nativeLook, page.settings?.ui?.robot_style || "pip", Kirigami.Theme.highlightColor)

    property var info: ({ set_up: false, archives: [], books: [], missing: [], download: { state: "idle" } })
    property bool guided: false
    readonly property bool setupBusy: busyId !== ""
    function goBack() {
        if (guided || !choosing) return false;  // in the wizard the choices are the page, not a step in it
        choosing = false;
        return true;
    }
    property bool choosing: false
    property string language: ""
    property bool loadingChoices: false
    property var offer: ({ found: [], offers: [], groups: [], free: 0, margin: 0, problem: "" })
    property bool keepUpdated: false
    signal libraryReady()
    property string busyId: ""
    property string problem: ""
    property string dismissedResult: ""  // the download result the user closed
    property string startedNote: ""  // the "Downloading…" report a started download put on the page
    // What is added follows the library's update setting; before anything is in use, the choices' own box.
    readonly property bool newPickUpdates: info.set_up ? info.auto_update === true : keepUpdated
    property var updateCheck: null
    readonly property var download: info.download || ({ state: "idle" })
    readonly property bool downloading: download.state === "checking_mirrors" || download.state === "downloading" || download.state === "verifying"
    readonly property int pollMs: 2000

    spacing: Kirigami.Units.smallSpacing

    function languageName(code) {
        const name = Qt.locale(code.replace(/-/g, "_")).nativeLanguageName;
        return name && name !== "C" ? name + " (" + code + ")" : code;
    }

    /** "28 MB" or "1.2 GB" (of 1024² and 1024³ bytes, as Kiwix lists them), the same as the choices' sizes. */
    function sizeText(bytes) {
        const gigabytes = bytes / 1024 / 1024 / 1024;
        if (gigabytes >= 0.95)
            return Messages.i18n("%1 GB", gigabytes >= 10 ? Math.round(gigabytes) : Math.round(gigabytes * 10) / 10);
        return Messages.i18n("%1 MB", Math.max(1, Math.round(bytes / 1024 / 1024)));
    }

    function archiveName(archive) {
        return archive.edition ? Messages.i18n("%1 (%2)", archive.title, archive.edition.toLowerCase()) : archive.title;
    }

    function refresh(finished) {
        const wasDownloading = library.downloading;
        library.page.client.request("GET", "/library", null, function(data) {
            const becameReady = !library.info.set_up && data.set_up;
            const grew = (data.books || []).length !== (library.info.books || []).length;
            library.info = data;
            if (wasDownloading && !library.downloading && library.startedNote) {
                // The download ended: its "Downloading…" note goes; OfflineDownloadProgress says how it ended.
                if (library.page.message === library.startedNote) library.page.report("", false);
                library.startedNote = "";
            }
            if ((wasDownloading && !library.downloading) || grew) {
                library.page.reload();
                if (library.choosing && !library.loadingChoices) library.loadChoices();
            }
            if (finished) finished();
            if (becameReady) library.libraryReady();
        }, function(data) {
            if (finished) finished();
            library.problem = data.error || Messages.i18n("Could not check your offline library. Try setup again.");
        });
    }

    function loadChoices() {
        library.loadingChoices = true;
        library.page.client.request("POST", "/library/choices", { language: library.language }, function(data) {
            library.loadingChoices = false;
            library.offer = data;
            library.language = data.language;
        }, function(data) {
            library.loadingChoices = false;
            library.problem = data.error || Messages.i18n("Could not look for archives");
        });
    }

    function call(path, body, id, after) {
        library.busyId = id;
        library.problem = "";
        library.page.client.request("POST", path, body, function(data) {
            if (data.message) {
                library.page.report(data.message, false);
            }
            library.startedNote = data.started ? (data.message || "") : "";
            library.page.reload();
            library.refresh(() => library.busyId = "");
            if (after) {
                after(data);
            }
        }, function(data) {
            library.busyId = "";
            library.problem = data.error || Messages.i18n("That did not work");
            library.refresh();
        });
    }

    function checkUpdate(download) {
        library.busyId = "update";
        library.problem = "";
        library.updateCheck = null;
        library.page.client.request("POST", "/library/update-now", { download: download }, function(data) {
            library.busyId = "";
            if (!download) library.updateCheck = data;
            library.refresh();
        }, function(data) {
            library.busyId = "";
            library.problem = data.error || Messages.i18n("Could not check for updates.");
            library.refresh();
        });
    }

    Component.onCompleted: {
        refresh();
        if (guided) {
            choosing = true;
            loadChoices();
        }
    }

    Timer {
        interval: library.pollMs
        repeat: true
        running: library.downloading
        onTriggered: library.refresh()
    }

    Dialogs.FileDialog {
        // A chooser is an ordinary window: belong to Happy Bot's own window, and let it step below
        // the chooser while open (PositionedWindow.qml). Not set by default for a dialog inside an item.
        parentWindow: library.Window.window
        onVisibleChanged: parentWindow?.chooserVisible?.(visible)
        id: archivePicker
        objectName: "existingArchive"
        title: Messages.i18n("Choose an archive")
        nameFilters: [Messages.i18n("Offline archives (*.zim)")]
        onAccepted: {
            const path = LocalPaths.path(selectedFile);
            library.call("/library/use", {choice: "archive:" + path, auto_update: false}, "archive");
        }
    }

    Flow {
        Layout.fillWidth: true
        visible: !library.guided
        spacing: Kirigami.Units.smallSpacing

        ThemedControls.Button {
            visible: !library.guided  // last on the wizard's page instead (`wizardOwnArchive`)
            text: Messages.i18n("Open an existing archive…")
            icon.name: "document-open"
            enabled: !library.downloading && library.busyId === ""
            onClicked: archivePicker.open()
        }

        SetupButton {
            accent: library.accent
            nativeLook: library.nativeLook
            visible: !library.guided
            text: Messages.i18n("Find archives and downloads…")
            icon.name: "run-build-configure"
            checkable: true
            checked: library.choosing
            enabled: !library.downloading && library.busyId === ""
            onToggled: {
                library.choosing = checked;
                if (checked) {
                    library.loadChoices();
                }
            }
        }


    }

    QQC2.Label {
        Layout.fillWidth: true
        visible: library.busyId === "download" && !library.downloading
        text: Messages.i18n("Starting download…")
    }

    // The queue occupies the same area as the download choices.
    OfflineDownloadProgress {
        Layout.fillWidth: true
        download: library.download
        dismissedResult: library.dismissedResult
        onStopRequested: library.call("/library/cancel", {}, "cancel")
        onResultDismissed: result => library.dismissedResult = result
    }

    ClosableMessage {
        Layout.fillWidth: true
        message: library.problem
        type: Kirigami.MessageType.Error
        onDismissed: library.problem = ""
    }

    // The choices, under "Find archives and downloads…".
    ColumnLayout {
        visible: library.choosing && !library.downloading
        Layout.fillWidth: true
        spacing: Kirigami.Units.largeSpacing

        RowLayout {
            visible: library.loadingChoices
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            ThemedControls.BusyIndicator {
                running: library.loadingChoices
                Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                Layout.preferredHeight: Kirigami.Units.iconSizes.medium
            }

            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("Looking for archives on this computer and what Kiwix offers…")
            }
        }

        Repeater {
            model: library.loadingChoices ? [] : library.offer.found

            ColumnLayout {
                id: found
                required property var modelData
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                RowLayout {
                    Layout.fillWidth: true

                    Kirigami.Heading {
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        level: 4
                        text: Messages.i18n("Already on this computer")
                    }
                    QQC2.Label {
                        text: found.modelData.in_use ? Messages.i18n("In use") : Messages.i18n("Recommended")
                        color: Kirigami.Theme.positiveTextColor
                        font: Kirigami.Theme.smallFont
                    }
                    ThemedControls.Button {
                        visible: !found.modelData.in_use
                        text: library.busyId === found.modelData.id ? Messages.i18n("Setting up…")
                            : found.modelData.archives.length > 1 ? Messages.i18n("Use these") : Messages.i18n("Use this")
                        icon.name: "dialog-ok-apply"
                        highlighted: true
                        enabled: library.busyId === ""
                        onClicked: library.call("/library/use", { choice: found.modelData.id, auto_update: library.newPickUpdates },
                                                found.modelData.id, () => library.choosing = library.guided)
                    }
                }

                QQC2.Label {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: Messages.i18n("%1 in %2 (%3). Nothing to download.",
                               found.modelData.archives.map(item => library.archiveName(item)).join(", "),
                               found.modelData.folder, library.sizeText(found.modelData.size))
                }

                QQC2.Label {
                    visible: found.modelData.updated_elsewhere.length > 0
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    font: Kirigami.Theme.smallFont
                    opacity: 0.7
                    text: found.modelData.updated_elsewhere
                }
            }
        }

        ThemedControls.Button {
            id: options
            objectName: "libraryDownloadOptions"
            visible: !library.loadingChoices
            checkable: true
            text: checked ? Messages.i18n("Hide download options") : Messages.i18n("Download options…")
        }
        ColumnLayout {
            visible: options.checked
            Layout.fillWidth: true
            RowLayout {
                visible: !library.loadingChoices && (library.offer.languages || []).length > 0
                QQC2.Label { text: Messages.i18n("Archive language") }
                AssistantComboBox {
                    objectName: "archiveLanguage"
                    Accessible.name: Messages.i18n("Archive language")
                    enabled: !library.loadingChoices && !library.busyId
                    model: library.offer.languages || []
                    currentIndex: model.indexOf(library.language)
                    displayText: currentIndex >= 0 ? library.languageName(model[currentIndex]) : Messages.i18n("Choose a language…")
                    delegate: ThemedControls.ItemDelegate {
                        themeOwner: library
                        required property string modelData
                        text: library.languageName(modelData)
                        width: ListView.view.width
                    }
                    onActivated: index => {
                        library.language = model[index];
                        library.loadChoices();
                    }
                }
            }

            // Where a download is saved, with its free space, and changing it.
            DownloadFolder {
                objectName: "libraryDownloadFolder"
                kind: "archives"
                visible: !library.loadingChoices && (library.offer.offers || []).length > 0
                Layout.fillWidth: true
                page: library.page
                nativeLook: library.nativeLook
                accent: library.accent
                onMoved: {
                    library.refresh();
                    library.loadChoices();
                }
            }

            SetupCheckBox {
                objectName: "newArchiveUpdates"
                visible: !library.loadingChoices && !library.info.set_up  // once one is in use, "Updates" above decides
                text: Messages.i18n("Check for updates each month")
                checked: library.keepUpdated
                onToggled: library.keepUpdated = checked
            }
        }

        OfflineArchiveChoices {
            objectName: "archiveChoices"
            visible: !library.loadingChoices && (library.offer.offers || []).length > 0
            Layout.fillWidth: true
            offers: library.loadingChoices ? [] : (library.offer.offers || [])
            groups: library.offer.groups || []
            free: library.offer.free || 0
            margin: library.offer.margin || 0
            language: library.language
            busy: library.busyId !== "" || library.downloading
            nativeLook: library.nativeLook
            accent: library.accent
            onDownloadRequested: books => library.call("/library/use", { books: books, auto_update: library.newPickUpdates },
                                                       "download", () => library.choosing = library.guided)
        }

        QQC2.Label {
            visible: !library.loadingChoices && (library.offer.problem || "").length > 0
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: library.offer.problem || ""
        }

        QQC2.Label {
            visible: !library.loadingChoices
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.7
            text: Messages.i18n("Downloads come from Kiwix (kiwix.org) and are checked before use.")
        }
    }

    Kirigami.Heading {
        visible: library.info.set_up
        level: 4
        text: Messages.i18n("In use")
    }
    QQC2.Label {
        visible: !library.info.set_up && !library.choosing && !library.downloading
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Keep reference sites on this computer, such as Wikipedia, a dictionary and your system's own wiki. Happy Bot finds their pages in Search the web, and the AI looks things up in them, without the internet.")
    }
    Repeater {
        model: library.info.set_up ? library.info.archives : []

        RowLayout {
            id: used
            required property var modelData
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("%1 · %2 · %3 · in %4", library.archiveName(used.modelData), library.sizeText(used.modelData.size),
                           used.modelData.build || Messages.i18n("your own file"), used.modelData.folder)
            }
            ThemedControls.Button {
                objectName: "stopUsing-" + used.modelData.book
                text: Messages.i18n("Stop using")
                icon.name: "list-remove"
                Accessible.name: Messages.i18n("Stop using %1", used.modelData.title)
                enabled: library.busyId === "" && !library.downloading
                onClicked: library.call("/library/remove", { book: used.modelData.book }, "remove")
            }
        }
    }
    QQC2.Label {
        objectName: "missingArchives"
        visible: (library.info.missing || []).length > 0
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        color: Kirigami.Theme.neutralTextColor
        text: Messages.i18n("Not found: %1. If they are on a drive that is not connected, connect it.", (library.info.missing || []).join(", "))
    }

    // Updates for the archives in use: one place for them, whatever else the page shows.
    OfflineLibraryUpdates {
        objectName: "libraryUpdates"
        visible: (library.info.books || []).length > 0
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.smallSpacing
        info: library.info
        check: library.updateCheck
        busy: library.busyId !== ""
        checking: library.busyId === "update"
        downloading: library.downloading
        nativeLook: library.nativeLook
        accent: library.accent
        onScheduleRequested: (enabled, download) => library.call("/library/auto-update", { enabled: enabled, download: download }, "auto")
        onCheckRequested: download => library.checkUpdate(download)
    }

    ThemedControls.Button {
        objectName: "turnLibraryOff"
        visible: library.info.set_up
        text: Messages.i18n("Turn off")
        icon.name: "edit-delete-remove"
        enabled: library.busyId === ""
        onClicked: library.call("/library/off", {}, "off")
    }

    // The wizard's last item: an archive the user already has.
    ColumnLayout {
        objectName: "wizardOwnArchive"
        visible: library.guided
        Layout.fillWidth: true
        Layout.topMargin: Kirigami.Units.largeSpacing
        spacing: Kirigami.Units.smallSpacing

        Kirigami.Separator { Layout.fillWidth: true }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("Already downloaded an archive (a .zim file)? Open it instead of downloading another.")
        }
        ThemedControls.Button {
            objectName: "openOwnArchive"
            text: Messages.i18n("Open an existing archive…")
            icon.name: "document-open"
            enabled: !library.downloading && library.busyId === ""
            onClicked: archivePicker.open()
        }
    }
}
