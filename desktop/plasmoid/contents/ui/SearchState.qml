// The field owns keyboard focus while these two sources finish independently.
// Keep explicit selections by identity, even when a late file changes the order.
import QtQml

QtObject {
    id: state

    property int revision: 0
    property string query: ""
    property bool active: false
    property bool waitingFiles: false
    property bool waitingQuick: false
    property bool enterQueued: false
    property string selectedId: ""
    property string fileError: ""
    property string quickError: ""
    property string notice: ""
    property var files: []
    property var quick: []
    readonly property bool searching: waitingFiles || waitingQuick
    readonly property bool recent: query.length === 0
    readonly property var matches: {
        // Show each heading once. Preserve the first-ranked quick result even
        // when the index interleaves settings pages and desktop applications.
        const groups = []
        for (const item of quick) {
            const type = item.action?.type
            const group = groups.find(items => items[0].action?.type === type)
            if (group)
                group.push(item)
            else
                groups.push([item])
        }
        return groups.reduce((rows, group) => rows.concat(group), files)
    }
    readonly property var rows: recent || !active ? matches : matches.concat([{
        id: "ask", kind: "ask", title: qsTr("Ask Happy Bot"),
        subtitle: qsTr("Chat is unavailable in this build")
    }])
    readonly property int selectedIndex: {
        if (selectedId.length > 0)
            return rows.findIndex(item => item.id === selectedId)
        return !recent && matches.length > 0 ? 0 : -1
    }
    readonly property var selected: selectedIndex < 0 ? null : rows[selectedIndex]

    signal chosen(var item)

    function reset(text, visible) {
        ++revision
        query = text.trim()
        active = visible
        files = []
        quick = []
        selectedId = ""
        fileError = ""
        quickError = ""
        notice = ""
        enterQueued = false
        waitingFiles = visible && !recent
        waitingQuick = visible
    }

    function receive(generation, fromFiles, items, problem) {
        if (revision !== generation || !active)
            return
        if (fromFiles) {
            files = items
            fileError = problem
            waitingFiles = false
        } else {
            quick = items
            quickError = problem
            waitingQuick = false
        }
        if (!searching && enterQueued) {
            enterQueued = false
            accept()
        }
    }

    function move(delta) {
        enterQueued = false
        if (!active || !rows.length || (searching && !matches.length))
            return
        const next = selectedIndex < 0 ? (delta > 0 ? 0 : rows.length - 1)
                                      : (selectedIndex + rows.length + delta) % rows.length
        selectedId = rows[next].id
    }

    function accept() {
        if (!active || (recent && !selectedId))
            return
        if (searching && !selectedId) {
            enterQueued = true
            return
        }
        // A miss never selects Ask. Only navigating to it or clicking it can
        // request the assistant, even after Enter during a slow search.
        if (selected)
            choose(selected.id)
    }

    function choose(id) {
        enterQueued = false
        const item = rows.find(hit => hit.id === id)
        if (!active || !item)
            return
        selectedId = id
        if (item.kind === "ask") {
            notice = qsTr("Chat isn’t available yet. No message was sent.")
            return
        }
        chosen(item)
    }
}
