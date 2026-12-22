/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "localPaths.js" as LocalPaths

/**
 * Pictures Happy Bot made (src/happy_bot/pictures.py): under the chat's `make_picture` step
 * (TranscriptEntry.qml, the tool's card from tools/picture_tools.py) and on the start screen's
 * "Make a picture" page (MakePicture.qml). Each picture is shown from its kept file (`file`, private
 * to the user) at the card's width, with the description it was drawn from written under it
 * (`pictureDrawnFrom`), what it cost when it cost something, and four actions: Save
 * (`POST /pictures/save`: a copy in the user's Pictures folder, whose path is then shown), Copy (the
 * picture on the clipboard, `POST /pictures/copy`), Open (the kept file in the user's picture viewer)
 * and Set as wallpaper (`POST /pictures/wallpaper`, which saves it first). `client` is anything with
 * `request(method, path, body, ok, fail)`: the session in chat, the daemon client on the start screen.
 * A picture whose file is gone (it was kept only as long as its conversation) says so. With `deletable`
 * (Make a picture) each picture also has Delete, which asks once and then deletes the kept picture and
 * takes it out of its picture session (`POST /pictures/delete` with `sessionId`); copies saved to the
 * Pictures folder stay. `deleted(id)` follows.
 */
ColumnLayout {
    id: card
    required property var pictures  // [{id, file, prompt, cost}]
    required property var client
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    property bool deletable: false
    property string sessionId: ""
    signal deleted(string id)
    spacing: Kirigami.Units.largeSpacing

    Repeater {
        model: card.pictures
        ColumnLayout {
            id: shown
            required property var modelData
            required property int index
            property string note: ""
            property bool failed: false
            property bool confirmDelete: false
            objectName: "picture-" + index
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            function act(action, done) {
                shown.note = "";
                card.client.request("POST", "/pictures/" + action, {id: shown.modelData.id}, data => {
                    shown.failed = false;
                    shown.note = done(data);
                }, data => {
                    shown.failed = true;
                    shown.note = data?.error || Messages.i18n("That did not work.");
                });
            }

            Image {
                id: image
                objectName: "pictureImage"
                Layout.fillWidth: true
                Layout.maximumWidth: Kirigami.Units.gridUnit * 24
                Layout.preferredHeight: status === Image.Ready ? width * implicitHeight / Math.max(1, implicitWidth) : 0
                source: shown.modelData.file ? LocalPaths.url(shown.modelData.file) : ""
                sourceSize.width: Kirigami.Units.gridUnit * 48
                fillMode: Image.PreserveAspectFit
                asynchronous: true
                Accessible.name: shown.modelData.prompt || Messages.i18n("A picture Happy Bot made")
            }
            // What it was drawn from, shown rather than in a hover tooltip, so a finger sees it too (roadmap Phase 27).
            QQC2.Label {
                objectName: "pictureDrawnFrom"
                visible: image.status === Image.Ready && !!shown.modelData.prompt
                Layout.fillWidth: true
                Layout.maximumWidth: Kirigami.Units.gridUnit * 24
                wrapMode: Text.Wrap
                maximumLineCount: 3
                elide: Text.ElideRight
                font: Kirigami.Theme.smallFont
                opacity: 0.8
                text: Messages.i18n("Drawn from: %1", shown.modelData.prompt || "")
            }
            QQC2.Label {
                visible: image.status === Image.Error || (!shown.modelData.file)
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                opacity: 0.8
                text: Messages.i18n("This picture is no longer kept. Pictures stay as long as their conversation.")
            }
            QQC2.Label {
                objectName: "pictureCost"
                visible: shown.modelData.cost === null || (shown.modelData.cost || 0) > 0
                font: Kirigami.Theme.smallFont
                opacity: 0.8
                text: shown.modelData.cost === null ? Messages.i18n("The cost of this picture is unknown.")
                    : Messages.i18n("This picture cost %1.", Number(shown.modelData.cost || 0).toLocaleString(Qt.locale(), "f", 3))
            }
            Flow {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
                visible: image.status === Image.Ready
                ThemedControls.Button {
                    objectName: "pictureSave"
                    text: Messages.i18n("Save")
                    icon.name: "document-save"
                    onClicked: shown.act("save", data => Messages.i18n("Saved to %1", data.path))
                }
                ThemedControls.Button {
                    objectName: "pictureCopy"
                    text: Messages.i18n("Copy")
                    icon.name: "edit-copy"
                    onClicked: shown.act("copy", () => Messages.i18n("Copied."))
                }
                ThemedControls.Button {
                    objectName: "pictureOpen"
                    text: Messages.i18n("Open")
                    icon.name: "document-open"
                    onClicked: Qt.openUrlExternally(LocalPaths.url(shown.modelData.file))
                }
                ThemedControls.Button {
                    objectName: "pictureDelete"
                    visible: card.deletable && !shown.confirmDelete
                    text: Messages.i18n("Delete")
                    icon.name: "edit-delete"
                    onClicked: shown.confirmDelete = true
                }
                ThemedControls.Button {
                    objectName: "pictureWallpaper"
                    text: Messages.i18n("Set as wallpaper")
                    icon.name: "preferences-desktop-wallpaper"
                    onClicked: shown.act("wallpaper", data => Messages.i18n("Your wallpaper is now this picture (saved to %1).", data.path))
                }
            }
            RowLayout {
                objectName: "pictureDeleteConfirm"
                visible: shown.confirmDelete
                QQC2.Label { text: Messages.i18n("Delete this picture? Copies you saved stay.") }
                ThemedControls.Button {
                    objectName: "pictureDeleteYes"
                    text: Messages.i18n("Delete")
                    icon.name: "edit-delete"
                    onClicked: card.client.request("POST", "/pictures/delete", {id: shown.modelData.id, session: card.sessionId},
                                                   () => { shown.confirmDelete = false; card.deleted(shown.modelData.id); },
                                                   data => { shown.confirmDelete = false; shown.failed = true;
                                                             shown.note = data?.error || Messages.i18n("That did not work."); })
                }
                ThemedControls.Button {
                    text: Messages.i18n("Keep it")
                    onClicked: shown.confirmDelete = false
                }
            }
            QQC2.Label {
                objectName: "pictureNote"
                visible: !!shown.note
                Layout.fillWidth: true
                wrapMode: Text.WrapAnywhere
                color: shown.failed ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
                font: Kirigami.Theme.smallFont
                text: shown.note
            }
        }
    }
}
