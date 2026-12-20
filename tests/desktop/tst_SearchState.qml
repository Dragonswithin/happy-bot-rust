import QtQuick
import QtTest
import "../ui" as Happy

TestCase {
    name: "InstantSearch"
    Happy.AssistantSession { id: client; autoConnect: false }
    Happy.SearchSelection { id: results; session: client; query: "tax" }
    SignalSpy { id: chosen; target: results; signalName: "activate" }
    SignalSpy { id: ask; target: results; signalName: "ask" }
    readonly property var first: ({id: "pdf", title: "tax.pdf", location: "/tax.pdf", kind: "file"})
    readonly property var second: ({id: "café", title: "tax café", location: "/tax café", kind: "file"})
    function init() {
        client.clearSearch()
        results.query = "tax"
        client.searchedText = "tax"
        client.searching = true
        chosen.clear()
        ask.clear()
    }
    function test_enterWhileSearching() {
        results.accept("tax")
        client.fileHits = [first, second]
        compare(chosen.count, 0)
        client.searching = false
        compare(chosen.count, 1)
        compare(chosen.signalArguments[0][0].id, first.id)
        compare(results.queued, "")
    }
    function test_enterAfterQuickCorrection() {
        client.fileHits = [first, second]
        client.searching = false
        results.query = "taxi"
        results.edited("taxi")
        results.query = "tax"
        results.edited("tax")
        results.accept("tax")
        compare(chosen.count, 1)
        compare(chosen.signalArguments[0][0].id, first.id)
        compare(results.queued, "")
        wait(250)
        compare(client.searching, false)
        compare(chosen.count, 1)
    }
    function test_enterAfterTrailingSpace() {
        client.fileHits = [first, second]
        client.searching = false
        results.edited("tax ")
        results.accept("tax ")
        compare(chosen.count, 1)
        compare(chosen.signalArguments[0][0].id, first.id)
        compare(results.queued, "")
    }
    function test_preserveSelectionAcrossSources() {
        client.fileHits = [first, second]
        results.move(1)
        compare(results.index, 1)
        client.quickHits = [{id: "app", title: "tax", kind: "quick", action: {type: "launch"}}]
        compare(results.index, 2)
        results.accept("tax")
        client.searching = false
        compare(chosen.signalArguments[0][0].id, second.id)
    }
    function test_oneHeadingPerKind() {
        client.quickHits = ["settings", "launch", "settings", "launch"].map(
            (type, i) => ({id: String(i), kind: "quick", action: {type}}))
        compare(client.hits.map(hit => hit.id), ["1", "3", "0", "2"])
    }
    function test_ignoreLateRepliesAndForgetPendingActivation() {
        results.accept("tax")
        results.query = "new"
        results.edited("new")
        client.fileHits = [first]
        client.searching = false
        compare(chosen.count, 0)
        client.clearSearch()
        compare(results.queued, "")
    }
    function test_missAndFailureRequireExplicitAsk() {
        results.accept("tax")
        client.searchError = "unavailable"
        client.searching = false
        results.accept("tax")
        compare(results.index, -1)
        compare(ask.count, 0)
        results.move(1)
        verify(results.explicitAsk)
        results.accept("tax")
        compare(ask.signalArguments[0][0], "tax")
        compare(chosen.count, 0)
    }
    function test_recentRequiresNavigation() {
        client.clearSearch()
        client.showingRecent = true
        client.recentHits = [first, second]
        results.query = ""
        results.accept("")
        compare(chosen.count, 0)
        // As the original: Up from the field recalls earlier requests and selects no chip.
        results.move(-1)
        results.accept("")
        compare(chosen.count, 0)
        results.move(1)
        results.move(1)
        results.move(1)
        results.accept("")
        compare(chosen.signalArguments[0][0].id, second.id, "the selection stops at the last chip")
    }
}
