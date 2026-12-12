/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * Home's date and time page (the "calendar" button, AssistantWelcome.qml; ResultsView.qml shows
 * it while `session.showingCalendar`), so the panel's clock is needed less (the maintainer, 2026-11-30):
 *
 * - the time and date, large, kept current (`now`, every second while shown);
 * - a month (`month`, paged with the arrows, "Today" back), weeks starting on the locale's first day; days
 *   with events carry a dot, today a ring, and a click picks the day (`selected`);
 * - the picked day's events, and on today also what comes up in the next week, from the user's calendar
 *   (`GET /calendar/events`, src/happy_bot/calendar_routes.py, through the same code as the AI's agenda
 *   tool). Without a calendar account it says so and offers the setup wizard's Calendar & mail step
 *   (`setupRequested`); a calendar that cannot be read says why;
 * - world clocks (`GET`/`POST /calendar/clocks`): the time in the cities the user added by name, each
 *   removable, up to the daemon's limit.
 *
 * Events are marked on the day they start. `session` is AssistantSession.qml (its `request`). Requests run
 * only while the page is `visible`.
 */
ColumnLayout {
    id: page

    required property var session
    property color accent: Kirigami.Theme.highlightColor
    property bool nativeLook: false
    signal setupRequested()

    property date now: new Date()
    property date month: new Date(now.getFullYear(), now.getMonth(), 1)
    property date selected: new Date(now.getFullYear(), now.getMonth(), now.getDate())
    property var monthEvents: []  // the shown month's events ({title, start, end, all_day, location, id})
    property var upcoming: []  // today and the next week's, when today is picked
    property bool setUp: true
    property string problem: ""
    property var clocks: []
    property int clockLimit: 4
    property string clockProblem: ""
    property int requests: 0  // guards against an older month's reply landing after a newer one

    spacing: Kirigami.Units.largeSpacing

    function key(day) {
        return Qt.formatDate(day, "yyyy-MM-dd");
    }
    function sameDay(a, b) {
        return key(a) === key(b);
    }
    function occursOn(event, dayKey) {
        const start = event.start.substring(0, 10);
        // All-day CalDAV dates carry no timezone. The end is the first day outside the event.
        return event.all_day && event.end ? start <= dayKey && dayKey < event.end : start === dayKey;
    }
    function eventsOn(day) {
        const wanted = key(day);
        return page.monthEvents.filter(event => occursOn(event, wanted));
    }
    function when(event) {
        if (event.all_day) return Messages.i18n("All day");
        const start = new Date(event.start), end = new Date(event.end);
        return start.toLocaleTimeString(Qt.locale(), Locale.ShortFormat) + "–" + end.toLocaleTimeString(Qt.locale(), Locale.ShortFormat);
    }
    // The month's grid: from the week holding its first day, six weeks.
    readonly property var cells: {
        const first = new Date(month.getFullYear(), month.getMonth(), 1);
        const weekStart = Qt.locale().firstDayOfWeek % 7;
        const back = (first.getDay() - weekStart + 7) % 7;
        const days = [];
        for (let index = 0; index < 42; index++)
            days.push(new Date(first.getFullYear(), first.getMonth(), 1 - back + index));
        return days;
    }

    function load() {
        if (!page.visible) return;
        const sequence = ++page.requests;
        const first = new Date(month.getFullYear(), month.getMonth(), 1);
        const length = new Date(month.getFullYear(), month.getMonth() + 1, 0).getDate();
        page.session.request("GET", "/calendar/events?start=" + key(first) + "&days=" + length, null, data => {
            if (sequence !== page.requests) return;
            page.setUp = data.set_up !== false;
            page.monthEvents = data.events || [];
            page.problem = "";
        }, data => {
            if (sequence !== page.requests) return;
            page.monthEvents = [];
            page.problem = data?.error || Messages.i18n("Your calendar could not be read.");
        });
        page.session.request("GET", "/calendar/events?start=" + key(page.now) + "&days=8", null, data => {
            if (sequence === page.requests) page.upcoming = data.events || [];
        }, data => {});
        loadClocks();
    }
    function loadClocks() {
        page.session.request("GET", "/calendar/clocks", null, data => {
            page.clocks = data.clocks || [];
            page.clockLimit = data.limit || 4;
        }, data => {});
    }
    function changeClocks(body) {
        page.clockProblem = "";
        page.session.request("POST", "/calendar/clocks", body, data => {
            page.clocks = data.clocks || [];
            cityField.text = "";
        }, data => page.clockProblem = data?.error || Messages.i18n("That clock could not be added."));
    }
    function showMonth(offset) {
        page.month = new Date(page.month.getFullYear(), page.month.getMonth() + offset, 1);
        load();
    }

    onVisibleChanged: {
        if (!visible) return;
        page.now = new Date();
        page.month = new Date(now.getFullYear(), now.getMonth(), 1);
        page.selected = new Date(now.getFullYear(), now.getMonth(), now.getDate());
        load();
    }
    Component.onCompleted: load()

    Timer {
        interval: 1000
        repeat: true
        running: page.visible
        onTriggered: {
            const before = page.now;
            page.now = new Date();
            if (page.now.getMinutes() !== before.getMinutes() && page.now.getMinutes() % 5 === 0) page.loadClocks();
        }
    }

    // --- now -------------------------------------------------------------------------------------------
    ColumnLayout {
        Layout.fillWidth: true
        spacing: 0
        QQC2.Label {
            objectName: "calendarTime"
            text: page.now.toLocaleTimeString(Qt.locale(), Locale.ShortFormat)
            font.pointSize: Kirigami.Theme.defaultFont.pointSize * 2.6
            font.weight: Font.Light
        }
        QQC2.Label {
            objectName: "calendarDate"
            text: page.now.toLocaleDateString(Qt.locale(), Locale.LongFormat)
            font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.15
            opacity: 0.8
        }
    }

    // --- the month ---------------------------------------------------------------------------------------
    RowLayout {
        Layout.fillWidth: true
        ThemedControls.ToolButton {
            objectName: "previousMonth"
            icon.name: "go-previous"
            Accessible.name: Messages.i18n("Previous month")
            onClicked: page.showMonth(-1)
        }
        QQC2.Label {
            objectName: "calendarMonth"
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: Qt.formatDate(page.month, "MMMM yyyy")
            font.weight: Font.DemiBold
        }
        ThemedControls.ToolButton {
            objectName: "calendarToday"
            visible: page.month.getMonth() !== page.now.getMonth() || page.month.getFullYear() !== page.now.getFullYear()
                || !page.sameDay(page.selected, page.now)
            text: Messages.i18n("Today")
            onClicked: {
                page.selected = new Date(page.now.getFullYear(), page.now.getMonth(), page.now.getDate());
                page.month = new Date(page.now.getFullYear(), page.now.getMonth(), 1);
                page.load();
            }
        }
        ThemedControls.ToolButton {
            objectName: "nextMonth"
            icon.name: "go-next"
            Accessible.name: Messages.i18n("Next month")
            onClicked: page.showMonth(1)
        }
    }

    GridLayout {
        objectName: "calendarGrid"
        Layout.fillWidth: true
        columns: 7
        rowSpacing: 0
        columnSpacing: 0

        Repeater {
            model: 7
            QQC2.Label {
                required property int index
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: Qt.locale().dayName((Qt.locale().firstDayOfWeek + index) % 7, Locale.ShortFormat)
                font: Kirigami.Theme.smallFont
                opacity: 0.7
            }
        }
        Repeater {
            model: page.cells
            ThemedControls.ItemDelegate {
                id: cell
                required property var modelData
                required property int index
                readonly property bool inMonth: modelData.getMonth() === page.month.getMonth()
                readonly property bool today: page.sameDay(modelData, page.now)
                readonly property bool busy: page.monthEvents.some(event => page.occursOn(event, page.key(modelData)))
                objectName: "calendarDay-" + page.key(modelData)
                themeOwner: page  // not the grid: a cell leaving with its month has no parent to ask
                Layout.fillWidth: true
                Layout.preferredHeight: Kirigami.Units.gridUnit * 2
                highlighted: page.sameDay(modelData, page.selected)
                Accessible.name: modelData.toLocaleDateString(Qt.locale(), Locale.LongFormat) + (busy ? ", " + Messages.i18n("has events") : "")
                onClicked: {
                    page.selected = modelData;
                    if (!inMonth) page.showMonth(modelData < page.month ? -1 : 1);
                }
                contentItem: Item {
                    Rectangle {  // today
                        anchors.centerIn: parent
                        width: Math.min(parent.width, parent.height) - 2
                        height: width
                        radius: width / 2
                        color: "transparent"
                        border.width: cell.today ? 2 : 0
                        border.color: page.nativeLook ? Kirigami.Theme.highlightColor : page.accent
                    }
                    QQC2.Label {
                        anchors.centerIn: parent
                        text: cell.modelData.getDate()
                        opacity: cell.inMonth ? 1 : 0.4
                        font.weight: cell.today ? Font.DemiBold : Font.Normal
                    }
                    Rectangle {  // has events
                        visible: cell.busy
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.bottom: parent.bottom
                        width: 4
                        height: 4
                        radius: 2
                        color: page.nativeLook ? Kirigami.Theme.highlightColor : page.accent
                    }
                }
            }
        }
    }

    // --- the picked day ----------------------------------------------------------------------------------
    Kirigami.Heading {
        level: 5
        text: page.sameDay(page.selected, page.now) ? Messages.i18n("Today") : page.selected.toLocaleDateString(Qt.locale(), Locale.LongFormat)
    }
    QQC2.Label {
        objectName: "calendarNotSetUp"
        Layout.fillWidth: true
        visible: !page.setUp
        wrapMode: Text.Wrap
        text: Messages.i18n("No calendar is connected. Set one up to see your events here.")
    }
    ThemedControls.Button {
        objectName: "calendarSetUp"
        visible: !page.setUp
        text: Messages.i18n("Set up a calendar…")
        icon.name: "view-calendar"
        onClicked: page.setupRequested()
    }
    QQC2.Label {
        objectName: "calendarProblem"
        Layout.fillWidth: true
        visible: page.problem.length > 0
        wrapMode: Text.Wrap
        color: Kirigami.Theme.negativeTextColor
        text: page.problem
    }
    QQC2.Label {
        objectName: "calendarDayEmpty"
        visible: page.setUp && !page.problem && page.eventsOn(page.selected).length === 0
        text: Messages.i18n("Nothing in the calendar.")
        opacity: 0.7
    }
    Repeater {
        objectName: "calendarDayEvents"
        model: page.eventsOn(page.selected)
        delegate: eventRow
    }

    Kirigami.Heading {
        level: 5
        visible: page.sameDay(page.selected, page.now) && comingUp.count > 0
        text: Messages.i18n("Coming up")
    }
    Repeater {
        id: comingUp
        model: page.sameDay(page.selected, page.now)
            ? page.upcoming.filter(event => !page.occursOn(event, page.key(page.now))) : []
        delegate: eventRow
    }

    Component {
        id: eventRow
        RowLayout {
            id: eventItem
            required property var modelData
            Layout.fillWidth: true
            spacing: Kirigami.Units.largeSpacing
            Rectangle {
                Layout.preferredWidth: 3
                Layout.fillHeight: true
                radius: 1
                color: page.nativeLook ? Kirigami.Theme.highlightColor : page.accent
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 0
                QQC2.Label {
                    Layout.fillWidth: true
                    text: eventItem.modelData.title
                    font.weight: Font.DemiBold
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                }
                QQC2.Label {
                    Layout.fillWidth: true
                    readonly property var event: eventItem.modelData
                    readonly property bool otherDay: event.start.substring(0, 10) !== page.key(page.selected)
                    text: (otherDay ? Qt.formatDate(new Date(event.start.substring(0, 10) + "T12:00:00"), "ddd d MMM") + " · " : "")
                        + page.when(event) + (event.location ? " · " + event.location : "")
                    font: Kirigami.Theme.smallFont
                    opacity: 0.75
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                }
            }
        }
    }

    // --- world clocks ------------------------------------------------------------------------------------
    Kirigami.Heading {
        level: 5
        Layout.topMargin: Kirigami.Units.smallSpacing
        text: Messages.i18n("World clocks")
    }
    Repeater {
        model: page.clocks
        RowLayout {
            id: clockRow
            required property var modelData
            required property int index
            objectName: "worldClock-" + index
            Layout.fillWidth: true
            QQC2.Label {
                Layout.fillWidth: true
                text: clockRow.modelData.label
                textFormat: Text.PlainText
            }
            QQC2.Label {
                text: Messages.i18n("%1, %2 (%3 h)", clockRow.modelData.time, clockRow.modelData.day, clockRow.modelData.offset)
                opacity: 0.8
            }
            ThemedControls.ToolButton {
                icon.name: "list-remove"
                Accessible.name: Messages.i18n("Remove %1", clockRow.modelData.label)
                onClicked: page.changeClocks({ remove: clockRow.modelData.zone })
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        visible: page.clocks.length < page.clockLimit
        ThemedControls.TextField {
            id: cityField
            objectName: "worldClockCity"
            Layout.fillWidth: true
            placeholderText: Messages.i18n("Add a city, such as Tokyo")
            onAccepted: if (text.trim()) page.changeClocks({ place: text.trim() })
        }
        ThemedControls.Button {
            objectName: "addWorldClock"
            enabled: cityField.text.trim().length > 0
            text: Messages.i18n("Add")
            icon.name: "list-add"
            onClicked: page.changeClocks({ place: cityField.text.trim() })
        }
    }
    QQC2.Label {
        objectName: "worldClockProblem"
        Layout.fillWidth: true
        visible: page.clockProblem.length > 0
        wrapMode: Text.Wrap
        color: Kirigami.Theme.negativeTextColor
        text: page.clockProblem
    }
}
