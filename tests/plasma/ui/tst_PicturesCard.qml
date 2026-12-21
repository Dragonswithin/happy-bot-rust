// SPDX-License-Identifier: MIT
// PicturesCard.qml, pictures Happy Bot made: one picture each with its cost when it cost something, and Save,
// Copy and Set as wallpaper asking the daemon (a fake `client`) about that picture, with the outcome shown.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 600
    height: 800
    function i18n(text, value) { return value === undefined ? text : String(text).replace("%1", value); }

    QtObject {
        id: client
        property var sent: []
        function request(method, path, body, ok, fail) {
            sent = sent.concat([{method, path, body}]);
            if (path === "/pictures/save") ok({path: "/home/user/Pictures/Happy Bot/fox-abc123.png"});
            else if (path === "/pictures/copy") fail({error: "Copying a picture needs wl-copy (from wl-clipboard)."});
            else ok({path: "/home/user/Pictures/Happy Bot/fox-abc123.png"});
        }
    }

    HappyBot.PicturesCard {
        id: card
        width: parent.width
        client: client
        pictures: [{id: "abc1230000000000", file: Qt.resolvedUrl("../plasmoid/io.github.dragonswithin.happybot/contents/images/happy-bot.svg").toString().replace("file://", ""),
                    prompt: "a fox", cost: 0.04},
                   {id: "def4560000000000", file: "", prompt: "gone", cost: 0}]
    }

    TestCase {
        name: "PicturesCard"
        when: windowShown

        function test_cost_and_actions_ask_about_that_picture() {
            const first = findChild(card, "picture-0");
            const second = findChild(card, "picture-1");
            verify(findChild(first, "pictureCost").visible);
            verify(!findChild(second, "pictureCost").visible);  // free pictures say nothing
            const save = findChild(first, "pictureSave");
            save.clicked();
            compare(client.sent[client.sent.length - 1].body.id, "abc1230000000000");
            verify(findChild(first, "pictureNote").text.indexOf("Happy Bot/fox-abc123.png") >= 0);
            findChild(first, "pictureCopy").clicked();
            verify(findChild(first, "pictureNote").text.indexOf("wl-copy") >= 0);  // a problem shows in place
            findChild(first, "pictureWallpaper").clicked();
            compare(client.sent[client.sent.length - 1].path, "/pictures/wallpaper");
        }
    }
}
