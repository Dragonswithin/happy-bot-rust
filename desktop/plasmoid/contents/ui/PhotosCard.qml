/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The photos a chat answer found (the `search_photos` tool,
 * src/happy_bot/tools/photo_search.py), under the tool's step in the
 * conversation (TranscriptEntry.qml): their thumbnails in rows, each with its
 * date and place written under it (`when`; shown, not a hover tooltip, so a
 * finger sees it too: roadmap Phase 27). A photo from the user's Immich (`immich_url`)
 * opens in Immich's web page, and its menu (right-click, or press and hold) adds "Open file" and
 * "Show in folder" when Immich keeps the file on this computer (`location`);
 * its thumbnail came with the daemon's result card (a `data:` image). A photo
 * from Happy Bot's own photo search is a file here: it opens as one, and its
 * thumbnail is a local file (the cached thumbnail or the photo, decoded small).
 * The same card shows the wizard's sample photos (PhotoSetup.qml).
 */
Flow {
    id: card
    required property var photos  // [{id, title, taken, place, thumbnail, immich_url, location, video}]
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    spacing: Kirigami.Units.smallSpacing

    function when(photo) {
        const taken = photo.taken ? new Date(photo.taken.substring(0, 10) + "T12:00:00").toLocaleDateString(Qt.locale(), Locale.ShortFormat) : "";
        return [taken, photo.place, photo.title].filter(part => !!part).join(" · ");
    }
    function open(photo) {
        Qt.openUrlExternally(photo.immich_url || "file://" + encodeURI(photo.location));
    }
    function folderOf(path) {
        return "file://" + encodeURI(path.substring(0, path.lastIndexOf("/")) || "/");
    }

    Repeater {
        model: card.photos
        QQC2.ItemDelegate {  // a bespoke tile: its own background follows the accent
            id: tile
            required property var modelData
            required property int index
            objectName: "photoTile-" + index
            width: Kirigami.Units.gridUnit * 5
            height: width + caption.height + Kirigami.Units.smallSpacing
            hoverEnabled: true
            Accessible.name: card.when(modelData)
            onClicked: card.open(modelData)
            onPressAndHold: menu.popup()  // for a finger (roadmap Phase 27); not also a click
            TapHandler {
                acceptedButtons: Qt.RightButton
                onTapped: menu.popup()
            }
            contentItem: Item {
                QQC2.Label {
                    id: caption
                    objectName: "photoCaption"
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    height: fontMetrics.height * 2
                    text: card.when(tile.modelData)
                    font: Kirigami.Theme.smallFont
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                    opacity: 0.8
                    FontMetrics { id: fontMetrics; font: Kirigami.Theme.smallFont }
                }
                Image {
                    id: picture
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.bottom: caption.top
                    anchors.bottomMargin: Kirigami.Units.smallSpacing
                    source: tile.modelData.thumbnail || ""
                    sourceSize.width: tile.width * 2
                    sourceSize.height: tile.width * 2
                    fillMode: Image.PreserveAspectCrop
                    asynchronous: true
                }
                Kirigami.Icon {
                    visible: picture.status !== Image.Ready
                    anchors.centerIn: picture
                    source: tile.modelData.video ? "video-x-generic" : "image-x-generic"
                    width: Kirigami.Units.iconSizes.large
                    height: width
                }
                Kirigami.Icon {
                    visible: !!tile.modelData.video
                    anchors.right: picture.right
                    anchors.bottom: picture.bottom
                    anchors.margins: Kirigami.Units.smallSpacing
                    source: "media-playback-start"
                    width: Kirigami.Units.iconSizes.small
                    height: width
                }
            }
            background: Rectangle {
                radius: Kirigami.Units.cornerRadius
                color: "transparent"
                border.width: tile.hovered || tile.visualFocus ? 2 : 0
                border.color: card.nativeLook ? Kirigami.Theme.highlightColor : card.accent
            }
            AssistantMenu {
                id: menu
                nativeLook: card.nativeLook
                accent: card.accent
                ThemedControls.MenuItem {
                    objectName: "photoOpenInImmich"
                    visible: !!tile.modelData.immich_url
                    text: Messages.i18n("Open in Immich")
                    icon.name: "internet-web-browser"
                    onTriggered: Qt.openUrlExternally(tile.modelData.immich_url)
                }
                ThemedControls.MenuItem {
                    objectName: "photoOpenFile"
                    text: Messages.i18n("Open file")
                    icon.name: "document-open"
                    enabled: !!tile.modelData.location
                    onTriggered: Qt.openUrlExternally("file://" + encodeURI(tile.modelData.location))
                }
                ThemedControls.MenuItem {
                    text: Messages.i18n("Show in folder")
                    icon.name: "document-open-folder"
                    enabled: !!tile.modelData.location
                    onTriggered: Qt.openUrlExternally(card.folderOf(tile.modelData.location))
                }
            }
        }
    }
}
