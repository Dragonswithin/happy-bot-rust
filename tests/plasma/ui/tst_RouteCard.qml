// SPDX-License-Identifier: MIT
// RouteCard.qml, a route from the directions tool: from and to, the travel time, the distance in the
// locale's units, and "Open route" only for an openstreetmap.org address. The button follows a switch
// between a mascot look and Native. ("Open route" is not pressed: it would open the browser.)
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 500
    height: 300
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    HappyBot.RouteCard {
        id: card
        width: parent.width
        accent: "#e0559b"
        route: ({kind: "route", mode: "drive", start: "Seattle", end: "Portland", km: "279.0", miles: "173.4",
                 duration: "3 h 25 min", url: "https://www.openstreetmap.org/directions?engine=fossgis_osrm_car&route=1%2C2%3B3%2C4"})
    }

    function look(control) {
        for (const child of control.children)
            if (child.theme && child.theme.nativeLook !== undefined) return child.theme.nativeLook;
        return undefined;
    }

    TestCase {
        name: "RouteCard"
        when: windowShown

        function test_the_route_shows_time_distance_and_opens_only_on_openstreetmap() {
            compare(findChild(card, "routeDuration").text, "3 h 25 min");
            compare(findChild(card, "routeDistance").text, card.usesMiles ? "173.4 mi" : "279.0 km");
            const open = findChild(card, "routeOpen");
            verify(open.visible);
            compare(look(open), false);
            card.nativeLook = true;
            tryVerify(() => look(open) === true);
            card.route = Object.assign({}, card.route, {url: "https://evil.example/route"});
            verify(!findChild(card, "routeOpen").visible);
        }
    }
}
