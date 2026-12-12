import QtQuick
import QtTest
import "../ui" as Happy

TestCase {
    name: "InstantSearch"
    Happy.SearchState { id: results }
    SignalSpy { id: chosen; target: results; signalName: "chosen" }
    readonly property var first: ({ id: "pdf", kind: "file" })
    readonly property var second: ({ id: "café", kind: "file" })
    readonly property var app: ({ id: "app1", kind: "quick" })
    readonly property var folder: ({ id: "dir2", kind: "quick" })

    function init() {
        results.reset(" tax return ", true)
        chosen.clear()
    }
    function test_enterWhileSearching() {
        compare(results.query, "tax return")
        results.accept()
        results.receive(results.revision, false, [app], "")
        compare(chosen.count, 0)
        results.receive(results.revision, true, [first, second], "")
        compare(chosen.count, 1)
        compare(chosen.signalArguments[0][0].id, first.id)
        verify(!results.enterQueued)
    }
    function test_preserveSelectionAcrossSources() {
        results.receive(results.revision, false, [app, folder], "")
        results.move(1)
        compare(results.selected.id, folder.id)
        results.receive(results.revision, true, [first, second], "")
        compare(results.selectedIndex, 3)
        results.accept()
        compare(chosen.signalArguments[0][0].id, folder.id)
        results.move(-1)
        compare(results.selected.id, app.id)
    }
    function test_oneHeadingPerKind() {
        const items = ["settings", "launch", "settings", "launch"].map(
            (type, i) => ({id: String(i), kind: "quick", action: {type: type}}))
        results.receive(results.revision, false, items, "")
        compare(results.matches.map(hit => hit.id), ["0", "2", "1", "3"])
        results.move(1)
        results.receive(results.revision, true, [first], "")
        compare(results.selected.id, "2")
        compare(results.selectedIndex, 2)
    }
    function test_ignoreLateRepliesAndForgetPendingActivation() {
        const old = results.revision
        results.accept()
        results.reset("new", true)
        results.receive(old, true, [first], "wrong error")
        results.receive(old, false, [app], "")
        compare(results.fileError, "")
        compare(results.matches.length, 0)
        results.receive(results.revision, true, [second], "")
        results.receive(results.revision, false, [], "")
        compare(chosen.count, 0)
        compare(results.selected.id, second.id)
        results.reset("", false)
        results.choose(second.id)
        compare(chosen.count, 0)
    }
    function test_missAndFailureRequireExplicitAsk() {
        for (const error of ["", "provider unavailable"]) {
            results.reset("a miss", true)
            results.accept()
            results.receive(results.revision, true, [], error)
            results.receive(results.revision, false, [], "")
            results.accept()
            compare(results.selectedIndex, -1)
            compare(results.notice, "")
            compare(results.fileError, error)
            compare(results.rows.length, 1)
            results.move(1)
            compare(results.selected.kind, "ask")
            results.accept()
            verify(results.notice.includes("No message"))
            compare(chosen.count, 0)
        }
    }
    function test_recentRequiresNavigation() {
        results.reset(" ", true)
        results.accept()
        results.receive(results.revision, false, [first, second], "")
        results.accept()
        compare(chosen.count, 0)
        compare(results.rows.length, 2)
        results.move(-1)
        results.accept()
        compare(chosen.signalArguments[0][0].id, second.id)
    }
}
