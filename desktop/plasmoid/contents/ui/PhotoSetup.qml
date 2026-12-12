/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import QtQuick.Dialogs as Dialogs
import QtCore as QtCore
import org.kde.kirigami as Kirigami

/**
 * The setup wizard's Photo search step (FirstRunSetup.qml): find photos by
 * what is in them and who through the user's Immich
 * (src/happy_bot/photo_library.py), or by date, place, camera and folder with
 * Happy Bot's own photo search (photo_index.py); `/photos` routes in
 * photo_routes.py.
 *
 * When photo search is off it offers, best first: "Use your Immich" when one
 * answers on this computer (`found`, with the folder its container keeps
 * photos in), "Connect my Immich" for one elsewhere, "Search my picture
 * folders" (Happy Bot's own; `mode` "folders": the folders, Pictures by
 * default, then `POST /photos` with `source` "folders" and the index's
 * progress from `GET /photos`), and "Set up Immich for me" (immich_setup.py)
 * when this computer can run it (`readiness`; otherwise why not). Connecting (`mode` "connect") takes the address and an API key,
 * says how to make one with only the permissions needed and opens Immich's
 * page for it, then "Test" shows a few of the user's photos
 * (`POST /photos/check`) and "Use this Immich" saves it (`POST /photos`).
 * Setting up (`mode` "install") asks for the name, email and password of the
 * user's Immich account and the picture folders Immich should read in place
 * (Pictures by default), then follows the setup's progress
 * (`POST`/`GET /photos/immich`). When photo search is on it says which Immich,
 * or how many photos the own index holds and its progress, and offers Change
 * and Turn off. `configured` and `turnedOff` tell the wizard.
 * `page` is the wizard's DaemonSettings.qml store; its client makes the
 * requests.
 */
ColumnLayout {
    id: photos
    required property var page
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    signal configured()
    signal turnedOff()

    property var info: null  // GET /photos
    property string mode: ""  // "", "connect", "folders" or "install"
    property string problem: ""
    property bool busy: false
    property var sample: []
    property bool tested: false
    property var pictures: []
    property var job: ({state: "idle", message: ""})
    readonly property bool working: job.state === "working"
    readonly property bool setupBusy: working || busy
    readonly property bool ownSearch: info?.source === "folders"
    readonly property bool reading: info?.index?.state === "reading"
    readonly property string keysPage: address.text.trim().replace(/\/+$/, "") + "/user-settings?isOpen=api-keys"
    spacing: Kirigami.Units.largeSpacing

    function load() {
        page.client.request("GET", "/photos", null, data => {
            photos.info = data;
            if (data.setup) photos.job = data.setup;
        }, data => { photos.problem = data.error || Messages.i18n("Could not read photo search."); });
    }
    function connect(found) {
        mode = "connect";
        problem = "";
        tested = false;
        sample = [];
        address.text = found?.url || info?.url || "";
        folder.text = found?.library_folder || info?.library_folder || "";
        key.text = "";
    }
    function request(method, path, body, done) {
        busy = true;
        problem = "";
        page.client.request(method, path, body, data => { photos.busy = false; done(data); },
                            data => { photos.busy = false; photos.problem = data.error || Messages.i18n("That did not work."); });
    }
    function test() {
        tested = false;
        request("POST", "/photos/check", {url: address.text, api_key: key.text || null, library_folder: folder.text,
                                          sample: true}, data => {
            photos.sample = data.sample || [];
            photos.tested = true;
        });
    }
    function save() {
        request("POST", "/photos", {enabled: true, url: address.text, api_key: key.text || null,
                                    library_folder: folder.text}, data => {
            photos.info = data;
            photos.mode = "";
            photos.page.reload();
            photos.configured();
        });
    }
    function turnOff() {
        request("POST", "/photos", {enabled: false}, data => {
            photos.info = data;
            photos.page.reload();
            photos.turnedOff();
        });
    }
    function useFolders() {
        request("POST", "/photos", {source: "folders", folders: photos.pictures}, data => {
            photos.info = data;
            photos.mode = "";
            photos.page.reload();
            photos.configured();
        });
    }
    function change() {
        if (ownSearch) {
            pictures = (info?.folders || []).slice();
            mode = "folders";
            problem = "";
        } else {
            connect(null);
        }
    }
    function install() {
        request("POST", "/photos/immich", {name: name.text, email: email.text, password: password.text,
                                           pictures: photos.pictures}, data => { photos.job = data; });
    }
    function picturesFolder() {
        return decodeURIComponent(String(QtCore.StandardPaths.writableLocation(QtCore.StandardPaths.PicturesLocation))
                                  .replace(/^file:\/\//, ""));
    }
    Component.onCompleted: {
        load();
        const pictures = picturesFolder();
        if (pictures) photos.pictures = [pictures];
    }
    Timer {  // the own index's progress
        interval: 2000
        repeat: true
        running: photos.reading && photos.visible
        onTriggered: photos.load()
    }
    Timer {
        interval: 2000
        repeat: true
        running: photos.working && photos.visible
        onTriggered: photos.page.client.request("GET", "/photos/immich", null, data => {
            const finished = photos.working && data.state === "done";
            photos.job = data;
            if (finished) {
                photos.page.reload();
                photos.load();
                photos.mode = "";
                photos.configured();
            }
        }, () => {})
    }

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Find your photos in Find a file and in chat. With Immich, the photo library app, Happy Bot finds them by what is in them and who, such as \"my dog at the beach\" or \"photos of Sarah\". Without it, Happy Bot finds them itself by when and where they were taken, the camera and the folder, such as \"Paris July 2023\".")
    }

    // On: which Immich, and the ways to change it.
    ColumnLayout {
        objectName: "photosOn"
        visible: !!photos.info?.enabled && photos.mode === ""
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font.weight: Font.DemiBold
            text: photos.ownSearch ? Messages.i18n("Photo search is on for your picture folders: %1 photos.", (photos.info?.index?.photos || 0).toLocaleString(Qt.locale(), "f", 0))
                                   : Messages.i18n("Photo search is on, with Immich at %1.", photos.info?.url || "")
        }
        QQC2.Label {
            objectName: "photoIndexProgress"
            visible: photos.ownSearch && (photos.reading || !!photos.info?.index?.message)
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            opacity: 0.8
            text: photos.info?.index?.message
                  || Messages.i18n("Reading your photos… %1 found so far.", (photos.info?.index?.photos || 0).toLocaleString(Qt.locale(), "f", 0))
        }
        ThemedControls.ProgressBar {
            visible: photos.ownSearch && photos.reading
            Layout.fillWidth: true
            indeterminate: true
        }
        RowLayout {
            ThemedControls.Button {
                objectName: "changePhotos"
                text: Messages.i18n("Change…")
                icon.name: "configure"
                onClicked: photos.change()
            }
            ThemedControls.Button {
                objectName: "turnOffPhotos"
                text: Messages.i18n("Turn off photo search")
                icon.name: "edit-delete-remove"
                enabled: !photos.busy
                onClicked: photos.turnOff()
            }
        }
    }

    // Off: the ways to start, best first.
    ColumnLayout {
        objectName: "photoChoices"
        visible: !photos.info?.enabled && photos.mode === "" && !photos.working && !!photos.info
        Layout.fillWidth: true
        spacing: Kirigami.Units.largeSpacing
        SetupChoice {
            objectName: "useFoundImmich"
            visible: !!photos.info?.found
            text: Messages.i18n("Use your Immich")
            hint: Messages.i18n("Found Immich %1 on this computer", photos.info?.found?.version || "")
            symbol: "camera-photo"
            accent: photos.accent
            nativeLook: photos.nativeLook
            onClicked: photos.connect(photos.info.found)
        }
        SetupChoice {
            objectName: "connectImmich"
            text: Messages.i18n("Connect my Immich")
            hint: Messages.i18n("An Immich you run on this or another computer")
            symbol: "network-server"
            accent: photos.accent
            nativeLook: photos.nativeLook
            onClicked: photos.connect(null)
        }
        SetupChoice {
            objectName: "searchFolders"
            text: Messages.i18n("Search my picture folders")
            hint: Messages.i18n("No other app: Happy Bot finds photos by date, place, camera and folder, but not by what is in them")
            symbol: "folder-pictures"
            accent: photos.accent
            nativeLook: photos.nativeLook
            onClicked: {
                photos.mode = "folders";
                photos.problem = "";
                if (!photos.pictures.length && photos.picturesFolder()) photos.pictures = [photos.picturesFolder()];
            }
        }
        SetupChoice {
            objectName: "installImmich"
            visible: !photos.info?.immich?.installed
            enabled: !!photos.info?.readiness?.ok
            text: Messages.i18n("Set up Immich for me")
            hint: photos.info?.readiness?.ok ? Messages.i18n("Happy Bot installs Immich on this computer and points it at your pictures")
                                             : (photos.info?.readiness?.problem || "")
            symbol: "download"
            accent: photos.accent
            nativeLook: photos.nativeLook
            onClicked: { photos.mode = "install"; photos.problem = ""; }
        }
    }

    // Connect an Immich the user runs.
    ColumnLayout {
        objectName: "connectForm"
        visible: photos.mode === "connect"
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        Kirigami.FormLayout {
            Layout.fillWidth: true
            ThemedControls.TextField {
                id: address
                objectName: "immichAddress"
                Kirigami.FormData.label: Messages.i18n("Immich address:")
                Layout.fillWidth: true
                placeholderText: "http://127.0.0.1:2283"
                onTextChanged: photos.tested = false
            }
            ThemedControls.PasswordField {
                id: key
                objectName: "immichKey"
                Kirigami.FormData.label: Messages.i18n("API key:")
                Layout.fillWidth: true
                placeholderText: photos.info?.has_key && address.text === photos.info?.url ? Messages.i18n("Saved") : Messages.i18n("Paste the key from Immich")
                onTextChanged: photos.tested = false
            }
            ThemedControls.TextField {
                id: folder
                objectName: "immichLibraryFolder"
                Kirigami.FormData.label: Messages.i18n("Library folder:")
                Layout.fillWidth: true
                placeholderText: Messages.i18n("Optional: where Immich keeps photos on this computer")
            }
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("To make a key in Immich: Account settings → API keys → New API key. Give it only these permissions: asset.read (search), asset.view (thumbnails) and person.read (people's names). The library folder lets Happy Bot open the photo files themselves; without it photos open in Immich.")
        }
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            ThemedControls.Button {
                text: Messages.i18n("Open Immich's API keys page")
                icon.name: "internet-web-browser"
                enabled: address.text.trim().length > 0
                onClicked: Qt.openUrlExternally(photos.keysPage)
            }
            ThemedControls.Button {
                objectName: "testImmich"
                text: photos.busy ? Messages.i18n("Testing…") : Messages.i18n("Test")
                enabled: !photos.busy && address.text.trim().length > 0
                onClicked: photos.test()
            }
            SetupButton {
                objectName: "useImmich"
                accent: photos.accent
                nativeLook: photos.nativeLook
                primary: true
                text: Messages.i18n("Use this Immich")
                enabled: photos.tested && !photos.busy
                onClicked: photos.save()
            }
        }
        QQC2.Label {
            visible: photos.tested
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Kirigami.Theme.positiveTextColor
            text: photos.sample.length ? Messages.i18n("It works. Some of your photos:") : Messages.i18n("It works. Immich has no photos yet.")
        }
        PhotosCard {
            visible: photos.tested && photos.sample.length > 0
            Layout.fillWidth: true
            photos: photos.sample
            nativeLook: photos.nativeLook
            accent: photos.accent
        }
    }

    // Happy Bot's own photo search: which folders.
    ColumnLayout {
        objectName: "foldersForm"
        visible: photos.mode === "folders"
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("Happy Bot reads when and where each photo was taken and the camera from the photo itself, and keeps a small list of them on this computer. Your photos are not copied or changed, and it keeps up with new ones.")
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("To name places it downloads GeoNames' free list of towns once (about 11 MB, from geonames.org, CC BY 4.0). Nothing about your photos leaves this computer.")
        }
        QQC2.Label { text: Messages.i18n("Picture folders:") }
        Repeater {
            model: photos.pictures
            RowLayout {
                required property string modelData
                Layout.fillWidth: true
                QQC2.Label { Layout.fillWidth: true; wrapMode: Text.WrapAnywhere; text: parent.modelData }
                ThemedControls.Button {
                    text: Messages.i18n("Remove")
                    onClicked: photos.pictures = photos.pictures.filter(path => path !== parent.modelData)
                }
            }
        }
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            ThemedControls.Button {
                text: Messages.i18n("Add a folder…")
                icon.name: "folder-open"
                onClicked: picker.open()
            }
            SetupButton {
                objectName: "useFolders"
                accent: photos.accent
                nativeLook: photos.nativeLook
                primary: true
                text: Messages.i18n("Search these folders")
                enabled: photos.pictures.length > 0 && !photos.busy
                onClicked: photos.useFolders()
            }
        }
    }

    // Set up Happy Bot's own Immich.
    ColumnLayout {
        objectName: "installForm"
        visible: photos.mode === "install" || photos.working || photos.job.state === "failed"
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("Happy Bot installs Immich in containers on this computer (it downloads several GB, and needs Podman or Docker and at least 4 GB of memory). Immich reads the picture folders below where they are: nothing is copied or changed. The account below is yours: use it to open Immich in your browser or its phone app.")
        }
        Kirigami.FormLayout {
            Layout.fillWidth: true
            enabled: !photos.working
            ThemedControls.TextField {
                id: name
                objectName: "immichName"
                Kirigami.FormData.label: Messages.i18n("Your name:")
                Layout.fillWidth: true
            }
            ThemedControls.TextField {
                id: email
                objectName: "immichEmail"
                Kirigami.FormData.label: Messages.i18n("Email:")
                Layout.fillWidth: true
                inputMethodHints: Qt.ImhEmailCharactersOnly
            }
            ThemedControls.PasswordField {
                id: password
                objectName: "immichPassword"
                Kirigami.FormData.label: Messages.i18n("Password:")
                Layout.fillWidth: true
                placeholderText: Messages.i18n("At least 8 characters")
            }
        }
        QQC2.Label { text: Messages.i18n("Picture folders Immich reads:") }
        Repeater {
            model: photos.pictures
            RowLayout {
                required property string modelData
                Layout.fillWidth: true
                QQC2.Label { Layout.fillWidth: true; wrapMode: Text.WrapAnywhere; text: parent.modelData }
                ThemedControls.Button {
                    text: Messages.i18n("Remove")
                    enabled: !photos.working
                    onClicked: photos.pictures = photos.pictures.filter(path => path !== parent.modelData)
                }
            }
        }
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            ThemedControls.Button {
                text: Messages.i18n("Add a folder…")
                icon.name: "folder-open"
                enabled: !photos.working
                onClicked: picker.open()
            }
            SetupButton {
                objectName: "startImmichSetup"
                accent: photos.accent
                nativeLook: photos.nativeLook
                primary: true
                icon.name: "download"
                text: photos.working ? Messages.i18n("Setting up Immich…") : Messages.i18n("Set up Immich")
                enabled: !photos.setupBusy && name.text.trim().length > 0 && email.text.indexOf("@") > 0
                         && password.text.length >= 8
                onClicked: photos.install()
            }
        }
        ThemedControls.ProgressBar {
            visible: photos.working
            Layout.fillWidth: true
            indeterminate: true
        }
        QQC2.Label {
            objectName: "immichSetupProgress"
            visible: !!photos.job.message && photos.job.state !== "failed"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: photos.job.message || ""
        }
    }

    ClosableMessage {
        objectName: "photoProblem"
        Layout.fillWidth: true
        message: photos.problem || (photos.job.state === "failed" ? photos.job.message : "")
        type: Kirigami.MessageType.Error
        onDismissed: { photos.problem = ""; if (photos.job.state === "failed") photos.job = {state: "idle", message: ""}; }
    }

    Dialogs.FolderDialog {
        // A chooser is an ordinary window: belong to Happy Bot's own window, and let it step below
        // the chooser while open (PositionedWindow.qml). Not set by default for a dialog inside an item.
        parentWindow: photos.Window.window
        onVisibleChanged: parentWindow?.chooserVisible?.(visible)
        id: picker
        title: photos.mode === "install" ? Messages.i18n("Choose a folder of pictures for Immich") : Messages.i18n("Choose a folder of pictures")
        onAccepted: {
            const path = decodeURIComponent(String(selectedFolder).replace(/^file:\/\//, ""));
            if (!photos.pictures.includes(path)) photos.pictures = photos.pictures.concat([path]);
        }
    }
}
