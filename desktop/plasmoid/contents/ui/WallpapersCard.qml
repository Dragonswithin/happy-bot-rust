/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import "localPaths.js" as LocalPaths

/**
 * The wallpaper picker under a chat's `wallpaper_choices` step (TranscriptEntry.qml; the tool and its card
 * are in src/happy_bot/tools/appearance.py, the list in src/happy_bot/wallpaper_catalog.py): one thumbnail
 * per wallpaper with its name, the one the desktop shows marked. A click sets that wallpaper
 * (`POST /wallpapers/set`, src/happy_bot/wallpaper_routes.py), which checks it took and can be undone like
 * any wallpaper change; the card then marks it and says so, or shows why it failed. "Wallpaper
 * settings…" opens KDE's own Wallpaper page in System Settings (`POST /quick/activate`, a settings
 * action), for its other wallpaper kinds and downloading more. Thumbnails are the package's picture
 * nearest a full-HD size, decoded small (`sourceSize`) and off the UI thread.
 * `client` is anything with `request(method, path, body, ok, fail)`: the session in chat.
 */
ColumnLayout {
    id: card
    required property var wallpapers  // [{name, target, preview, current}]
    required property var client
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    property string chosen: ""  // the target set from this card, which is then the one marked current
    property string busy: ""  // the target being set
    property string note: ""
    property bool failed: false
    spacing: Kirigami.Units.smallSpacing

    function isCurrent(item) {
        return card.chosen ? item.target === card.chosen : !!item.current;
    }

    function choose(item) {
        if (card.busy) return;
        card.busy = item.target;
        card.note = "";
        card.client.request("POST", "/wallpapers/set", { target: item.target }, data => {
            card.busy = "";
            card.failed = false;
            card.chosen = item.target;
            card.note = Messages.i18n("Wallpaper set to %1.", item.name);
        }, data => {
            card.busy = "";
            card.failed = true;
            card.note = data?.error || Messages.i18n("The wallpaper could not be set.");
        });
    }

    Flow {
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing

        Repeater {
            model: card.wallpapers
            QQC2.ItemDelegate {  // a bespoke tile: its own border follows the accent
                id: tile
                required property var modelData
                required property int index
                readonly property bool current: card.isCurrent(modelData)
                objectName: "wallpaperTile-" + index
                // Fixed sizes from the tile's width: sizes taken from the content would loop through the layout.
                readonly property real thumbHeight: Math.round((width - leftPadding - rightPadding) * 9 / 16)
                width: Kirigami.Units.gridUnit * 7
                height: topPadding + thumbHeight + Kirigami.Units.smallSpacing + label.implicitHeight + bottomPadding
                hoverEnabled: true
                enabled: !card.busy || card.busy === modelData.target
                padding: Kirigami.Units.smallSpacing
                Accessible.name: current ? Messages.i18n("%1, the wallpaper now", modelData.name) : Messages.i18n("Set %1 as the wallpaper", modelData.name)
                onClicked: card.choose(modelData)

                contentItem: Column {
                    spacing: Kirigami.Units.smallSpacing
                    Item {
                        id: thumb
                        width: parent.width
                        height: tile.thumbHeight
                        Image {
                            id: picture
                            anchors.fill: parent
                            source: tile.modelData.preview ? LocalPaths.url(tile.modelData.preview) : ""
                            sourceSize.width: Kirigami.Units.gridUnit * 14
                            fillMode: Image.PreserveAspectCrop
                            asynchronous: true
                        }
                        Kirigami.Icon {
                            visible: picture.status !== Image.Ready
                            anchors.centerIn: parent
                            source: "preferences-desktop-wallpaper"
                            width: Kirigami.Units.iconSizes.large
                            height: width
                        }
                        Kirigami.Icon {
                            objectName: "wallpaperCurrent"
                            visible: tile.current
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            anchors.margins: Kirigami.Units.smallSpacing
                            source: "checkmark"
                            width: Kirigami.Units.iconSizes.smallMedium
                            height: width
                        }
                        ThemedControls.BusyIndicator {
                            anchors.centerIn: parent
                            running: card.busy === tile.modelData.target
                            visible: running
                        }
                    }
                    QQC2.Label {
                        id: label
                        width: parent.width
                        text: tile.modelData.name
                        elide: Text.ElideRight
                        horizontalAlignment: Text.AlignHCenter
                        textFormat: Text.PlainText
                        font.weight: tile.current ? Font.DemiBold : Font.Normal
                    }
                }
                background: Rectangle {
                    radius: Kirigami.Units.cornerRadius
                    color: "transparent"
                    border.width: tile.current ? 2 : tile.hovered || tile.visualFocus ? 1 : 0
                    border.color: card.nativeLook ? Kirigami.Theme.highlightColor : card.accent
                }
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            objectName: "wallpaperNote"
            Layout.fillWidth: true
            visible: card.note.length > 0
            text: card.note
            color: card.failed ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
        }
        Item { Layout.fillWidth: true; visible: card.note.length === 0 }
        ThemedControls.Button {
            objectName: "wallpaperSettings"
            text: Messages.i18n("Wallpaper settings…")
            icon.name: "preferences-desktop-wallpaper"
            onClicked: card.client.request("POST", "/quick/activate",
                                           { action: { type: "settings", target: "kcm_wallpaper" } }, data => {}, data => {
                card.failed = true;
                card.note = data?.error || Messages.i18n("KDE's wallpaper settings could not be opened.");
            })
        }
    }
}
