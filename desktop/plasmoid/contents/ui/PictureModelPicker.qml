/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * Make a picture's model choice (MakePicture.qml), so the user changes the picture model without the setup
 * wizard. It lists the models the reviewed list offers this computer (`info.local.models`, from
 * `GET /pictures`; picture_setup.py `readiness`), each marked when it can only make new pictures, still needs
 * downloading (with its size) or may not fit. Choosing another shows "Use it" or "Download and use"; that
 * runs the same background job as the wizard (`POST /pictures/local` with `"test": false`, so no test picture)
 * and follows it with `GET /pictures/local` every `pollInterval` ms, showing its progress. When it finishes,
 * `switched()` asks the page to read the settings again.
 *
 * Only Happy Bot's own generator (`info.service` "local") has models to choose here; a connected or online
 * service is shown by name and changed in the wizard. `editing` (a picture is chosen to change) adds a note
 * when the model in use cannot change pictures. `info.setup` resumes a switch already running when the page
 * opens. `session` is AssistantSession.qml: its `request` reaches the daemon.
 */
ColumnLayout {
    id: picker
    required property var session
    property var info: null  // GET /pictures
    property bool editing: false
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    property int pollInterval: 1500
    signal switched()

    readonly property bool local: info?.service === "local"
    readonly property var models: local ? (info?.local?.models || []) : []
    readonly property string inUse: info?.local?.model || info?.model || ""
    readonly property var current: models.find(item => item.id === inUse) || null
    property string chosen: ""  // the model picked in the list; the one in use until then
    readonly property var picked: models.find(item => item.id === (chosen || inUse)) || null
    property var job: ({state: "idle", message: ""})
    readonly property bool working: job.state === "working"
    readonly property bool cannotEdit: editing && current !== null && !current.edits
    property string problem: ""
    spacing: Kirigami.Units.smallSpacing
    visible: !!info?.enabled

    function label(item) {
        const notes = [];
        if (!item.edits) notes.push(Messages.i18n("new pictures only"));
        if (!item.downloaded) notes.push(Messages.i18n("%1 GB to download", item.download_gb));
        if (!item.fits) notes.push(Messages.i18n("may be slow here"));
        return notes.length ? Messages.i18n("%1 (%2)", item.title, notes.join(", ")) : item.title;
    }
    function use() {
        if (!picked) return;
        problem = "";
        session.request("POST", "/pictures/local", {model: picked.id, test: false},
                        data => { picker.job = data; },
                        data => { picker.problem = data?.error || Messages.i18n("The model could not be changed."); });
    }
    onInfoChanged: {
        if (info?.setup?.state === "working") job = info.setup;
        if (chosen === inUse) chosen = "";
    }

    Timer {
        interval: picker.pollInterval
        repeat: true
        running: picker.working
        onTriggered: picker.session.request("GET", "/pictures/local", null, data => {
            picker.job = data;
            if (data.state === "done") {
                picker.chosen = "";
                picker.switched();
            } else if (data.state === "failed") {
                picker.problem = data.message || Messages.i18n("The model could not be changed.");
            }
        }, () => {})
    }

    RowLayout {
        visible: picker.local && picker.models.length > 0
        spacing: Kirigami.Units.smallSpacing
        Layout.fillWidth: true
        QQC2.Label { text: Messages.i18n("Model:") }
        AssistantComboBox {
            id: modelBox
            objectName: "pictureModel"
            Layout.fillWidth: true
            Layout.maximumWidth: Kirigami.Units.gridUnit * 24
            nativeLook: picker.nativeLook
            accent: picker.accent
            enabled: !picker.working
            model: picker.models.map(item => picker.label(item))
            currentIndex: Math.max(0, picker.models.findIndex(item => item.id === (picker.chosen || picker.inUse)))
            onActivated: index => { picker.chosen = picker.models[index].id; picker.problem = ""; }
        }
        ThemedControls.Button {
            objectName: "pictureUseModel"
            visible: !picker.working && picker.picked !== null && picker.picked.id !== picker.inUse
            text: picker.picked?.downloaded ? Messages.i18n("Use it") : Messages.i18n("Download and use")
            icon.name: picker.picked?.downloaded ? "dialog-ok-apply" : "download"
            onClicked: picker.use()
        }
    }
    QQC2.Label {
        objectName: "pictureService"
        visible: !picker.local && !!picker.info?.enabled
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Pictures are made by %1. Change it in the setup wizard.", picker.info?.model || picker.info?.service || "")
    }
    QQC2.Label {
        objectName: "pictureModelAbout"
        visible: !picker.working && picker.picked !== null && picker.picked.id !== picker.inUse
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: picker.picked?.about || ""
    }
    QQC2.Label {
        objectName: "pictureModelCannotEdit"
        visible: picker.cannotEdit && !picker.working
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        text: Messages.i18n("%1 can only make new pictures. Choose a model that can change pictures.", picker.current?.title || "")
    }
    ThemedControls.ProgressBar {
        objectName: "pictureModelProgress"
        visible: picker.working
        Layout.fillWidth: true
        from: 0
        to: Math.max(1, picker.job.total || 0)
        value: Math.min(picker.job.completed || 0, to)
        indeterminate: !(picker.job.total > 0)
    }
    QQC2.Label {
        visible: picker.working
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: picker.job.message || ""
    }
    ClosableMessage {
        objectName: "pictureModelProblem"
        Layout.fillWidth: true
        message: picker.problem
        type: Kirigami.MessageType.Error
        onDismissed: picker.problem = ""
    }
}
