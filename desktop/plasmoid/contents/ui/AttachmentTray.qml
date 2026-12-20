/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

ColumnLayout {
    id: tray
    required property var session
    readonly property bool hasContent: !!session.staged?.length || !!session.messageError || !!session.attachmentError || !!session.checkingFiles

    ListView {
        id: files
        Layout.fillWidth: true
        Layout.preferredHeight: Math.min(contentHeight, Kirigami.Units.gridUnit * 5)
        clip: true
        model: tray.session.staged || []
        QQC2.ScrollBar.vertical: QQC2.ScrollBar {}
        delegate: RowLayout {
            id: row
            required property var modelData
            required property int index
            width: files.width
            height: Kirigami.Units.gridUnit * 2.25
            Image {
                visible: row.modelData.kind === "image"
                Layout.preferredWidth: row.height
                Layout.preferredHeight: row.height
                sourceSize.width: 80
                sourceSize.height: 80
                fillMode: Image.PreserveAspectFit
                asynchronous: true
                source: visible ? "file://" + row.modelData.path.split("/").map(encodeURIComponent).join("/") : ""
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 0
                QQC2.Label {
                    Layout.fillWidth: true
                    text: row.modelData.name
                    textFormat: Text.PlainText
                    elide: Text.ElideMiddle
                }
                QQC2.Label {
                    Layout.fillWidth: true
                    visible: !!row.modelData.preview
                    text: (row.modelData.preview || "").replace(/\s+/g, " ")
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    font: Kirigami.Theme.smallFont
                }
            }
            ThemedControls.ToolButton {
                objectName: "removeAttachment"
                text: Messages.i18n("Remove %1", row.modelData.name)
                display: QQC2.AbstractButton.IconOnly
                icon.name: "list-remove"
                enabled: !tray.session.busy && !tray.session.checkingFiles
                onClicked: {
                    tray.session.setStaged(tray.session.stagingKey, tray.session.staged.filter((_, i) => i !== row.index))
                    tray.session.attachmentError = ""
                }
            }
        }
    }
    // The attachment check and vision note clear themselves.
    ClosableMessage {
        objectName: "attachmentMessage"
        Layout.fillWidth: true
        type: tray.session.checkingFiles ? Kirigami.MessageType.Information : Kirigami.MessageType.Warning
        message: tray.session.messageError || tray.session.attachmentError || (tray.session.incompatibleImage ? Messages.i18n("Choose a model with vision or remove the image.")
            : tray.session.checkingFiles ? Messages.i18n("Checking attachments…") : "")
        showCloseButton: !!tray.session.messageError || !!tray.session.attachmentError
        onDismissed: {
            if (tray.session.messageError) tray.session.messageError = ""
            else tray.session.attachmentError = ""
        }
    }
}
