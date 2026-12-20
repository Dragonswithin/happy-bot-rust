// SPDX-License-Identifier: MIT
// The panel and the window use the same Enter rule. Selection follows the
// identity of a result as the independent quick, file and web lookups finish.
pragma ComponentBehavior: Bound
import QtQuick

Item {
    id: picker
    required property var session
    required property string query
    property bool active: true
    property bool explicitAsk: false
    property string selected: ""
    property string queued: ""
    property bool recentOnEmpty: session.finding
    readonly property int index: {
        if (explicitAsk) return -1
        const row = selected ? session.hits.findIndex(h => identity(h) === selected) : -1
        if (row >= 0) return row
        return session.showingRecent || !session.hits.length ? -1 : 0
    }
    signal activate(var hit)
    signal ask(string text)
    signal recall(int delta)
    visible: false

    function identity(hit) {
        return hit.id || hit.location || JSON.stringify(hit.action)
    }
    function reset() {
        delay.stop()
        queued = ""
        selected = ""
        explicitAsk = false
    }
    function edited(text) {
        reset()
        if (!active) return
        if (text.trim()) delay.restart()
        else {
            session.clearSearch()
            if (recentOnEmpty) session.showRecent()
        }
    }
    function move(delta) {
        queued = ""
        if (delay.running || (query && session.searchedText !== query)) return
        const count = session.hits.length
        if (!count) {
            if (!session.searching) {
                if (query && delta > 0) explicitAsk = true
                else if (explicitAsk) explicitAsk = false
                else recall(delta)
            }
            return
        }
        const current = index < 0 ? (session.showingRecent ? -1 : count) : index
        // As the original: Up from the field before the recent chips recalls earlier requests, and the
        // selection stops at either end instead of wrapping.
        if (session.showingRecent && current < 0 && delta < 0) {
            recall(delta)
            return
        }
        const next = session.showingRecent ? Math.max(-1, Math.min(count - 1, current + delta))
                                          : Math.max(0, Math.min(count, current + delta))
        explicitAsk = next === count
        selected = explicitAsk || next < 0 ? "" : identity(session.hits[next])
    }
    function accept(text) {
        text = text.trim()
        if (!active || text !== query) return
        delay.stop()
        queued = ""
        if (explicitAsk && text) { ask(text); return }
        // A quick correction can return to a completed query before the
        // timer fires. No new searchingChanged signal will arrive for it.
        if (text && (session.searching || session.searchedText !== text)) {
            queued = text
            if (session.searchedText !== text) session.search(text)
            return
        }
        if (index >= 0) activate(session.hits[index])
    }
    onActiveChanged: if (!active) reset()
    Timer {
        id: delay
        interval: picker.session.finder === "web" ? 600 : 200
        onTriggered: if (picker.active && picker.query) picker.session.search(picker.query)
    }
    Connections {
        target: picker.session
        function onSearchReset() { picker.reset() }
        function onSearchingChanged() {
            if (picker.session.searching || !picker.queued) return
            const text = picker.queued
            picker.queued = ""
            if (picker.active && text === picker.query && picker.session.searchedText === text
                && picker.index >= 0) picker.activate(picker.session.hits[picker.index])
        }
    }
}
