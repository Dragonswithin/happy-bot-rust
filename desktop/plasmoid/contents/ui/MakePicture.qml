/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The start screen's "Make a picture" page (ResultsView.qml shows it while `session.showingPictures`):
 * pictures from a description without going through the chat (src/happy_bot/picture_routes.py
 * `POST /pictures/make`). The user types what to draw, picks a size (`pictures.SIZES`: square, wide, tall)
 * and a style, which is added to the description in words; "Change a picture…" picks a picture file to
 * change instead of starting afresh, and shows it under the buttons until it is cleared. The picture model is
 * chosen, and downloaded when needed, right here (PictureModelPicker.qml, from the same `GET /pictures` as
 * `ready`); Make waits while a model is being switched and while the one in use cannot change a picture.
 *
 * Words are not drawn as typed: the daemon first writes them out as a full description (an AI on this
 * computer, when set up; the page says "Writing the description…"), since a picture model takes every word
 * literally ("make me" became a person, "Big Sur" a bear). The description used is shown under the
 * pictures, and "Edit and redraw" puts it in the field to be drawn exactly as written (`asWritten`).
 *
 * The pictures made here form one picture session (`sessionId`, picture_sessions.py), listed under
 * Conversations; opening it there shows this page with them (`GET /pictures/session`), and new pictures
 * are added to it. "Start a new set" begins another; `sessionStarted(id)` tells the view a new one was
 * saved. Each picture has PicturesCard.qml's Save, Copy, Open, Set as wallpaper and Delete. The daemon
 * makes a picture in the background (a minute or more); the page asks for its progress every
 * `pollInterval` ms while it works. When picture making is not set up it says so and offers the setup
 * wizard (`setupRequested`). `session` is AssistantSession.qml: its `request` reaches the daemon.
 */
ColumnLayout {
    id: page
    required property var session
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    property int pollInterval: 1500
    property string sessionId: ""
    property var job: ({state: "idle", pictures: [], error: ""})
    property var shown: []  // this session's pictures, oldest first
    property string description: ""  // the description the last picture was drawn from
    property bool ready: true  // picture making is set up
    property var info: null  // GET /pictures: the service, and the models offered for PictureModelPicker.qml
    property string problem: ""
    property var editing: []
    property bool asWritten: false
    readonly property bool working: job.state === "working"
    readonly property bool hasDraft: words.text.length > 0 || editing.length > 0
    readonly property var styles: [
        {id: "", label: Messages.i18n("No particular style")},
        {id: "a photograph", label: Messages.i18n("Photo")},
        {id: "a colourful illustration", label: Messages.i18n("Illustration")},
        {id: "a watercolour painting", label: Messages.i18n("Watercolour")},
        {id: "a 3D render", label: Messages.i18n("3D render")},
        {id: "pixel art", label: Messages.i18n("Pixel art")},
        {id: "a pencil sketch", label: Messages.i18n("Sketch")},
    ]
    signal setupRequested()
    signal sessionStarted(string id)
    spacing: Kirigami.Units.largeSpacing

    function load() {
        session.request("GET", "/pictures", null, data => { page.info = data; page.ready = !!data.enabled; }, () => {});
        session.request("GET", "/pictures/make", null, data => {
            if (data.state === "working") page.job = data;  // a picture still being made shows its progress
        }, () => {});
        loadSession();
    }
    function loadSession() {
        if (!sessionId) {
            shown = [];
            description = "";
            return;
        }
        session.request("GET", "/pictures/session?id=" + encodeURIComponent(sessionId), null, data => {
            page.shown = data.pictures || [];
            page.description = page.shown.length ? (page.shown[page.shown.length - 1].prompt || "") : "";
        }, data => { page.shown = []; page.problem = data?.error || ""; });
    }
    function make() {
        const style = page.styles[styleBox.currentIndex].id;
        const prompt = words.text.trim() + (style && !page.asWritten ? ", as " + style : "");
        page.problem = "";
        session.request("POST", "/pictures/make", {prompt: prompt, size: ["square", "wide", "tall"][sizeBox.currentIndex],
                                                   edit: page.editing, session: page.sessionId, as_written: page.asWritten},
                        data => { page.job = data; },
                        data => { page.problem = data?.error || Messages.i18n("The picture could not be made."); });
    }
    function finished(data) {
        page.job = data;
        if (data.state !== "done") return;
        page.asWritten = false;
        words.text = "";
        if (data.session && data.session !== page.sessionId) {
            page.sessionId = data.session;
            page.sessionStarted(data.session);
        } else {
            page.loadSession();
        }
    }
    function startAfresh() {
        sessionId = "";
        shown = [];
        job = {state: "idle", pictures: [], error: ""};
        editing = [];
        asWritten = false;
        words.text = "";
        sessionStarted("");
    }
    onSessionIdChanged: loadSession()
    Component.onCompleted: load()
    onVisibleChanged: if (visible) load()

    Timer {
        interval: page.pollInterval
        repeat: true
        running: page.working
        onTriggered: page.session.request("GET", "/pictures/make", null, data => {
            if (data.state === "working") page.job = data;
            else page.finished(data);
        }, () => {})
    }

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: page.ready ? Messages.i18n("Describe the picture you want. Happy Bot writes it out in full and makes it with the image service you set up.")
                         : Messages.i18n("Picture making is not set up yet.")
    }
    ThemedControls.Button {
        objectName: "picturesSetUp"
        visible: !page.ready
        text: Messages.i18n("Set up picture making…")
        icon.name: "configure"
        onClicked: page.setupRequested()
    }

    ColumnLayout {
        visible: page.ready
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        ThemedControls.TextArea {
            id: words
            objectName: "pictureDescription"
            Layout.fillWidth: true
            Layout.minimumHeight: Kirigami.Units.gridUnit * 4
            wrapMode: TextEdit.Wrap
            enabled: !page.working
            placeholderText: page.editing.length ? Messages.i18n("What to change, such as \"make it night time\"")
                                                 : Messages.i18n("Such as \"a red fox reading a book under a tree, autumn leaves\"")
            onTextChanged: if (!text) page.asWritten = false
        }
        QQC2.Label {
            objectName: "pictureAsWritten"
            visible: page.asWritten
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("This description is drawn exactly as written.")
        }
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            QQC2.Label { text: Messages.i18n("Size:") }
            AssistantComboBox {
                id: sizeBox
                objectName: "pictureSize"
                nativeLook: page.nativeLook
                accent: page.accent
                enabled: !page.working
                model: [Messages.i18n("Square"), Messages.i18n("Wide"), Messages.i18n("Tall")]
            }
            QQC2.Label { text: Messages.i18n("Style:"); visible: !page.asWritten }
            AssistantComboBox {
                id: styleBox
                objectName: "pictureStyle"
                visible: !page.asWritten
                nativeLook: page.nativeLook
                accent: page.accent
                enabled: !page.working
                model: page.styles.map(style => style.label)
            }
        }
        PictureModelPicker {
            id: modelPicker
            Layout.fillWidth: true
            session: page.session
            info: page.info
            editing: page.editing.length > 0
            nativeLook: page.nativeLook
            accent: page.accent
            pollInterval: page.pollInterval
            onSwitched: page.load()
        }
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            ThemedControls.Button {
                objectName: "pictureChooseEdit"
                text: page.editing.length ? Messages.i18n("Change: %1", page.editing[0].split("/").pop()) : Messages.i18n("Change a picture…")
                icon.name: "document-edit"
                enabled: !page.working
                onClicked: picker.open()
            }
            ThemedControls.ToolButton {
                visible: page.editing.length > 0
                icon.name: "edit-clear"
                text: Messages.i18n("Start afresh")
                display: QQC2.AbstractButton.IconOnly
                onClicked: page.editing = []
            }
            Item { Layout.fillWidth: true }
            SetupButton {
                objectName: "pictureMake"
                accent: page.accent
                nativeLook: page.nativeLook
                primary: true
                icon.name: "draw-brush"
                text: page.working ? (page.job.step === "describing" ? Messages.i18n("Writing the description…") : Messages.i18n("Drawing…"))
                    : page.editing.length ? Messages.i18n("Change it") : Messages.i18n("Make it")
                enabled: !page.working && !modelPicker.working && !modelPicker.cannotEdit && words.text.trim().length > 0
                onClicked: page.make()
            }
        }
        // The picture being changed, so the user sees what they picked before describing the change.
        Image {
            id: editPreview
            objectName: "pictureEditPreview"
            visible: page.editing.length > 0 && status === Image.Ready
            Layout.alignment: Qt.AlignLeft
            Layout.preferredWidth: Math.min(Kirigami.Units.gridUnit * 14, implicitWidth)
            Layout.preferredHeight: Layout.preferredWidth * implicitHeight / Math.max(1, implicitWidth)
            source: page.editing.length ? "file://" + encodeURI(page.editing[0]) : ""
            sourceSize.width: Kirigami.Units.gridUnit * 28
            fillMode: Image.PreserveAspectFit
            asynchronous: true
            Accessible.role: Accessible.Graphic
            Accessible.name: Messages.i18n("The picture to change")
        }
        QQC2.Label {
            objectName: "pictureEditUnreadable"
            visible: page.editing.length > 0 && editPreview.status === Image.Error
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("This picture cannot be shown here.")
        }
        ThemedControls.ProgressBar {
            visible: page.working
            Layout.fillWidth: true
            indeterminate: true
        }
        QQC2.Label {
            objectName: "pictureDescribed"
            visible: page.working && !!page.job.description
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("Drawing: %1", page.job.description || "")
        }
        ClosableMessage {
            objectName: "pictureProblem"
            Layout.fillWidth: true
            message: page.problem || (page.job.state === "failed" ? page.job.error : "")
            type: Kirigami.MessageType.Error
            onDismissed: { page.problem = ""; if (page.job.state === "failed") page.job = {state: "idle", pictures: [], error: ""}; }
        }
        PicturesCard {
            objectName: "madePictures"
            visible: page.shown.length > 0
            Layout.fillWidth: true
            pictures: page.shown.slice().reverse()  // newest first
            client: page.session
            sessionId: page.sessionId
            deletable: true
            nativeLook: page.nativeLook
            accent: page.accent
            onDeleted: page.loadSession()
        }
        ColumnLayout {
            objectName: "pictureDescriptionUsed"
            visible: !page.working && !!page.description
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.8
                text: Messages.i18n("The newest picture was drawn from: %1", page.description)
            }
            RowLayout {
                ThemedControls.Button {
                    objectName: "pictureEditDescription"
                    text: Messages.i18n("Edit and redraw")
                    icon.name: "document-edit"
                    onClicked: {
                        words.text = page.description;
                        page.asWritten = true;
                        page.editing = [];
                        words.forceActiveFocus();
                    }
                }
                ThemedControls.Button {
                    objectName: "pictureNewSet"
                    text: Messages.i18n("Start a new set")
                    icon.name: "list-add"
                    onClicked: page.startAfresh()
                }
            }
        }
    }

    Dialogs.FileDialog {
        id: picker
        parentWindow: page.Window.window
        onVisibleChanged: parentWindow?.chooserVisible?.(visible)
        title: Messages.i18n("Choose a picture to change")
        nameFilters: [Messages.i18n("Pictures (*.png *.jpg *.jpeg *.webp)")]
        onAccepted: page.editing = [decodeURIComponent(String(selectedFile).replace(/^file:\/\//, ""))]
    }
}
