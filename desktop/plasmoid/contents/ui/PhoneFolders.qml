/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "localPaths.js" as LocalPaths

/**
 * One list of folders that a paired phone may use (PhoneSetup.qml).
 *
 * `folders` is what the daemon says. Adding or removing one only emits `changed` with the
 * list that is wanted, and the row appears or goes when the daemon has accepted it.
 */
ColumnLayout {
    id: list
    required property string title
    required property string none   // shown while the list is empty
    required property var folders
    signal changed(var folders)
    spacing: Kirigami.Units.smallSpacing

    function add(path) {
        if (path && !folders.includes(path)) changed(folders.concat([path]));
    }

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: list.title
    }
    QQC2.Label {
        objectName: "phoneNoFolders"
        visible: list.folders.length === 0
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        opacity: 0.8
        text: list.none
    }
    Repeater {
        model: list.folders
        RowLayout {
            id: row
            required property string modelData
            Layout.fillWidth: true
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.WrapAnywhere
                textFormat: Text.PlainText
                text: row.modelData
            }
            ThemedControls.Button {
                objectName: "phoneFolderRemove"
                text: Messages.i18n("Remove")
                Accessible.name: Messages.i18n("Remove %1", row.modelData)
                onClicked: list.changed(list.folders.filter(path => path !== row.modelData))
            }
        }
    }
    ThemedControls.Button {
        objectName: "phoneFolderAdd"
        text: Messages.i18n("Add a folder…")
        icon.name: "folder-add"
        onClicked: pick.open()
    }
    Dialogs.FolderDialog {
        // A chooser is an ordinary window: belong to Happy Bot's own window, and let it step below
        // the chooser while open (PositionedWindow.qml). Not set by default for a dialog inside an item.
        parentWindow: list.Window.window
        onVisibleChanged: parentWindow?.chooserVisible?.(visible)
        id: pick
        title: Messages.i18n("Choose a folder for this phone")
        onAccepted: list.add(LocalPaths.path(selectedFolder))
    }
}
