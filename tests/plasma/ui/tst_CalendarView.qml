// SPDX-License-Identifier: MIT
// CalendarView.qml, the start screen's date and time page: the time and date, a month with today ringed and
// days with events dotted, the picked day's events, "Set up a calendar…" without an account, and world clocks
// added by city and removed. The daemon is a fake `session`; checked in the mascot look and Native.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 640
    height: 900
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }

    readonly property date today: new Date()
    function key(day) { return Qt.formatDate(day, "yyyy-MM-dd"); }

    QtObject {
        id: daemon
        property var sent: []
        property bool setUp: true
        property var clocks: []
        function request(method, path, body, ok, fail) {
            sent = sent.concat([{method, path, body}]);
            if (path.indexOf("/calendar/events") === 0) {
                ok({ok: true, set_up: setUp, events: setUp ? [
                    {title: "Dentist", start: key(today) + "T09:30", end: key(today) + "T10:30", all_day: false,
                     location: "Main St", id: "/cal/1.ics"},
                    {title: "Holiday", start: key(new Date(today.getFullYear(), today.getMonth(), today.getDate() + 2)),
                     end: "", all_day: true, location: "", id: "/cal/2.ics"}] : []});
            } else if (path === "/calendar/clocks" && method === "GET") {
                ok({ok: true, clocks: clocks, limit: 4});
            } else if (path === "/calendar/clocks") {
                if (body.place === "atlantis") { fail({error: "No time zone is named after “atlantis”."}); return; }
                clocks = body.remove ? clocks.filter(clock => clock.zone !== body.remove)
                    : clocks.concat([{zone: "Asia/Tokyo", label: "Tokyo", time: "09:00", day: "Tuesday", offset: "+17"}]);
                ok({ok: true, clocks: clocks, limit: 4});
            }
        }
    }

    HappyBot.CalendarView {
        id: page
        width: parent.width
        session: daemon
        accent: "#72c8bf"
    }
    SignalSpy { id: setup; target: page; signalName: "setupRequested" }

    TestCase {
        name: "CalendarView"
        when: windowShown

        function init() {
            daemon.sent = [];
            daemon.setUp = true;
            daemon.clocks = [];
            page.load();
        }

        function test_the_time_the_month_and_todays_events_data() {
            return [{tag: "mascot", nativeLook: false}, {tag: "Native", nativeLook: true}];
        }
        function test_the_time_the_month_and_todays_events(look) {
            page.nativeLook = look.nativeLook;
            compare(findChild(page, "calendarTime").text, page.now.toLocaleTimeString(Qt.locale(), Locale.ShortFormat));
            // The locale's short time, not ISO "17:56:00" (Qt.formatTime reads Locale.ShortFormat as Qt.ISODate).
            verify(!/^\d\d:\d\d:\d\d$/.test(findChild(page, "calendarTime").text));
            compare(findChild(page, "calendarMonth").text, Qt.formatDate(today, "MMMM yyyy"));
            const first = new Date(today.getFullYear(), today.getMonth(), 1);
            const length = new Date(today.getFullYear(), today.getMonth() + 1, 0).getDate();
            verify(daemon.sent.some(req => req.path === "/calendar/events?start=" + key(first) + "&days=" + length));
            const todayCell = findChild(page, "calendarDay-" + key(today));
            verify(todayCell.today && todayCell.highlighted && todayCell.busy);
            verify(!findChild(page, "calendarDayEmpty").visible);
            verify(!findChild(page, "calendarSetUp").visible);
        }

        function test_picking_another_day_shows_its_events() {
            const later = new Date(today.getFullYear(), today.getMonth(), today.getDate() + 2);
            page.selected = later;
            if (later.getMonth() !== today.getMonth()) page.showMonth(1);
            tryVerify(() => page.eventsOn(page.selected).length === 1);
            compare(page.eventsOn(page.selected)[0].title, "Holiday");
            compare(page.when(page.eventsOn(page.selected)[0]), "All day");
            findChild(page, "calendarToday").clicked();
            verify(page.sameDay(page.selected, today));
        }

        function test_without_a_calendar_it_offers_setup() {
            daemon.setUp = false;
            page.load();
            const button = findChild(page, "calendarSetUp");
            tryVerify(() => button.visible);
            verify(findChild(page, "calendarNotSetUp").visible);
            button.clicked();
            compare(setup.count, 1);
        }

        function test_world_clocks_are_added_by_city_and_removed() {
            const field = findChild(page, "worldClockCity");
            field.text = "atlantis";
            findChild(page, "addWorldClock").clicked();
            verify(findChild(page, "worldClockProblem").text.indexOf("atlantis") >= 0);
            field.text = "Tokyo";
            findChild(page, "addWorldClock").clicked();
            compare(daemon.sent[daemon.sent.length - 1].body, {place: "Tokyo"});
            const row = findChild(page, "worldClock-0");
            tryVerify(() => row && row.visible);
            compare(field.text, "");
            page.changeClocks({remove: "Asia/Tokyo"});
            tryVerify(() => !findChild(page, "worldClock-0"));
        }
    }
}
