// SPDX-License-Identifier: MIT
// WallpapersCard.qml, the chat's wallpaper picker: one tile per wallpaper with the current one marked; a click
// asks the daemon (a fake `client`) to set exactly that wallpaper and then marks it, a refusal shows in place,
// and "Wallpaper settings…" asks for KDE's Wallpaper page. Checked in the mascot look and Native.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 600
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }

    readonly property string picture: Qt.resolvedUrl("../plasmoid/io.github.dragonswithin.happybot/contents/images/happy-bot.svg")
        .toString().replace("file://", "")

    QtObject {
        id: client
        property var sent: []
        property bool refuse: false
        function request(method, path, body, ok, fail) {
            sent = sent.concat([{method, path, body}]);
            if (refuse) fail({error: "Changing the wallpaper is switched off in Happy Bot's settings."});
            else ok({ok: true});
        }
    }

    HappyBot.WallpapersCard {
        id: card
        width: parent.width
        client: client
        accent: "#72c8bf"
        wallpapers: [{name: "Hanabi", target: "/usr/share/wallpapers/Next", preview: picture, current: true},
                     {name: "Nebula", target: "/home/user/Pictures/Wallpapers/Nebula.jpg", preview: picture, current: false}]
    }

    TestCase {
        name: "WallpapersCard"
        when: windowShown

        function init() {
            client.sent = [];
            client.refuse = false;
            card.chosen = "";
            card.note = "";
        }

        function test_a_click_sets_that_wallpaper_and_marks_it_data() {
            return [{tag: "mascot", nativeLook: false}, {tag: "Native", nativeLook: true}];
        }
        function test_a_click_sets_that_wallpaper_and_marks_it(look) {
            card.nativeLook = look.nativeLook;
            const first = findChild(card, "wallpaperTile-0");
            const second = findChild(card, "wallpaperTile-1");
            verify(findChild(first, "wallpaperCurrent").visible);
            verify(!findChild(second, "wallpaperCurrent").visible);
            compare(second.Accessible.name, "Set Nebula as the wallpaper");
            waitForRendering(second);
            mouseClick(second);
            compare(client.sent[0].path, "/wallpapers/set");
            compare(client.sent[0].body, {target: "/home/user/Pictures/Wallpapers/Nebula.jpg"});
            verify(findChild(second, "wallpaperCurrent").visible);
            verify(!findChild(first, "wallpaperCurrent").visible);
            compare(findChild(card, "wallpaperNote").text, "Wallpaper set to Nebula.");
        }

        function test_a_refusal_shows_and_settings_open_kdes_page() {
            client.refuse = true;
            findChild(card, "wallpaperTile-1").clicked();
            verify(findChild(card, "wallpaperNote").text.indexOf("switched off") >= 0);
            verify(findChild(findChild(card, "wallpaperTile-0"), "wallpaperCurrent").visible);  // nothing changed
            client.refuse = false;
            findChild(card, "wallpaperSettings").clicked();
            const last = client.sent[client.sent.length - 1];
            compare(last.path, "/quick/activate");
            compare(last.body.action, {type: "settings", target: "kcm_wallpaper"});
        }
    }
}
