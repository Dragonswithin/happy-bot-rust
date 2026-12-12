import QtQuick
import "HappyBot/Bridge" as Bridge

Item {
    id: session
    visible: false

    property string configuredUrl: ""
    property var health: ({})
    property bool connecting: true
    property bool checking: false
    property bool opening: false
    readonly property bool recovery: health.status === "recovery"
    readonly property bool ready: health.status === "idle"
    readonly property var source: health.services?.file_search ?? ({})
    readonly property var ui: health.ui ?? ({})
    readonly property string problem: {
        if (recovery)
            return qsTr("Fix config.json and restart Happy Bot. %1").arg(health.settings_error)
        if (!ready)
            return connecting ? qsTr("Connecting to Happy Bot…")
                              : qsTr("Start the Happy Bot session daemon to search.")
        return source.problem?.error ?? ""
    }
    readonly property string sourceName: {
        const names = { baloo: "Baloo", plocate: "plocate", folders: qsTr("Home folder"),
                        stdio: qsTr("File index"), http: qsTr("File index") }
        return names[source.backend] ?? qsTr("File search")
    }

    signal opened()
    readonly property SearchState state: SearchState {
        onChosen: item => session.activate(item)
    }
    readonly property SearchTheme theme: SearchTheme { ui: session.ui }
    readonly property Bridge.Presentation presentation: Bridge.Presentation {}

    function call(client, revision, request) {
        request.url = configuredUrl
        client.send(revision, JSON.stringify(request))
    }
    function parse(raw) {
        try {
            return JSON.parse(raw)
        } catch (_) {
            return { ok: false, error: qsTr("Invalid reply from the Happy Bot client.") }
        }
    }
    function check() {
        if (!enabled || checking)
            return
        checking = true
        call(statusClient, 0, { operation: "status" })
    }
    function edit(text) {
        debounce.stop()
        searchClient.cancel()
        quickClient.cancel()
        if (!state.active || !ready)
            check()
        state.reset(text, true)
        if (!ready)
            return
        if (state.recent) {
            runSearch()
        } else {
            debounce.restart()
        }
    }
    function runSearch() {
        if (!ready || !state.active)
            return
        if (state.waitingFiles) {
            if (source.eligible)
                call(searchClient, state.revision, { operation: "search", text: state.query })
            else
                state.receive(state.revision, true, [], "")
        }
        call(quickClient, state.revision, { operation: "quick", text: state.query })
    }
    function accept(text) {
        if (opening)
            return
        if (!state.active || text.trim() !== state.query)
            edit(text)
        state.accept()
        if (debounce.running) {
            debounce.stop()
            runSearch()
        }
    }
    function activate(item) {
        if (!ready || opening)
            return
        opening = true
        state.notice = ""
        const request = item.kind === "quick" ? { operation: "activate", action: item.action }
                : { operation: "open", text: item.location, id: item.id }
        call(openClient, state.revision, request)
    }
    function dismiss() {
        debounce.stop()
        searchClient.cancel()
        quickClient.cancel()
        state.reset("", false)
    }

    Timer { id: debounce; interval: 200; onTriggered: session.runSearch() }
    Timer {
        interval: 4000
        running: session.enabled && (!session.ready || session.state.active)
        repeat: true
        onTriggered: session.check()
    }
    Component.onCompleted: check()
    onConfiguredUrlChanged: {
        if (!connecting) {
            checking = false
            health = ({})
            check()
        }
    }

    Bridge.Request {
        id: statusClient
        onReceived: (revision, raw) => {
            const data = session.parse(raw)
            const changed = session.health.pid !== data.pid || session.health.status !== data.status
            const initial = session.connecting
            session.health = data
            session.connecting = false
            session.checking = false
            if (!session.state.active)
                return
            if (!session.ready) {
                const text = session.state.query
                session.dismiss()
                session.state.query = text
                session.state.active = true
            } else if (initial) {
                // Preserve a fast Enter while discovery is in progress.
                session.runSearch()
            } else if (changed) {
                // Never replay an activation against a replacement daemon.
                session.edit(session.state.query)
            }
        }
    }
    Bridge.Request {
        id: searchClient
        onReceived: (revision, raw) => {
            const data = session.parse(raw)
            session.state.receive(revision, true, data.hits ?? [], data.error ?? "")
        }
    }
    Bridge.Request {
        id: quickClient
        onReceived: (revision, raw) => {
            const data = session.parse(raw)
            session.state.receive(revision, false, data.results ?? [], data.error ?? "")
        }
    }
    Bridge.Request {
        id: openClient
        onReceived: (revision, raw) => {
            session.opening = false
            if (revision !== session.state.revision)
                return
            const data = session.parse(raw)
            if (data.ok) {
                session.dismiss()
                session.opened()
            } else {
                session.state.notice = data.error ?? qsTr("Could not open this result.")
            }
        }
    }
}
