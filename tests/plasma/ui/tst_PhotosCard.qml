// SPDX-License-Identifier: MIT
// PhotosCard.qml, the photos a chat answer found: one tile per photo with its date and place as its accessible
// name, a video marked as such, "Open file" offered only for a photo kept on this computer, and "Open in Immich"
// only for a photo from Immich (one from Happy Bot's own photo search is a file here); the menu opens on a
// right-click or a held press.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 600
    height: 400
    function i18n(text, value) { return value === undefined ? text : String(text).replace("%1", value); }

    HappyBot.PhotosCard {
        id: card
        width: parent.width
        photos: [{id: "a1", title: "IMG_0001.jpg", taken: "2025-07-04T10:00:00.000Z", place: "Seattle, USA", thumbnail: "",
                  immich_url: "http://127.0.0.1:2283/photos/a1", location: "/home/user/Pictures/IMG_0001.jpg", video: false},
                 {id: "a2", title: "rex.mp4", taken: "", place: "", thumbnail: "", immich_url: "http://127.0.0.1:2283/photos/a2",
                  location: "", video: true},
                 {id: "/home/user/Pictures/own.jpg", title: "own.jpg", taken: "2023-07-04T15:20:11", place: "Paris, France",
                  thumbnail: "", immich_url: "", location: "/home/user/Pictures/own.jpg", video: false}]
    }

    TestCase {
        name: "PhotosCard"
        when: windowShown

        function test_a_tile_per_photo_with_where_and_when() {
            const first = findChild(card, "photoTile-0");
            const second = findChild(card, "photoTile-1");
            verify(first && second);
            verify(first.Accessible.name.indexOf("Seattle, USA") >= 0 && first.Accessible.name.indexOf("IMG_0001.jpg") >= 0);
            compare(second.Accessible.name, "rex.mp4");
            const files = [];
            for (const tile of [first, second]) {
                const open = findChild(tile, "photoOpenFile");
                files.push(open.enabled);
            }
            compare(files, [true, false]);  // only the photo kept on this computer opens as a file
        }

        function test_a_photo_from_the_own_photo_search_is_a_file_here() {
            const own = findChild(card, "photoTile-2");
            const immich = findChild(card, "photoTile-0");
            verify(own.Accessible.name.indexOf("Paris, France") >= 0);
            const shown = [];
            for (const tile of [own, immich]) {  // a menu's items show only while it is open
                if (tile === own) {  // a finger holds; a mouse right-clicks
                    const touch = touchEvent(tile);
                    touch.press(0, tile, tile.width / 2, tile.height / 2).commit();
                    wait(Qt.styleHints.mousePressAndHoldInterval + 200);
                    touch.release(0, tile, tile.width / 2, tile.height / 2).commit();
                } else {
                    mouseClick(tile, tile.width / 2, tile.height / 2, Qt.RightButton);
                }
                tryVerify(() => findChild(tile, "photoOpenFile").visible);
                shown.push(findChild(tile, "photoOpenInImmich").visible);
                keyClick(Qt.Key_Escape);
                tryVerify(() => !findChild(tile, "photoOpenFile").visible);
            }
            compare(shown, [false, true]);
            verify(findChild(own, "photoOpenFile").enabled);
        }
    }
}
