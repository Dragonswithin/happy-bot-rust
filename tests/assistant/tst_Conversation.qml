import QtQuick
import QtTest
import "../ui" as Happy

TestCase {
    name: "AssistantBridge"
    Happy.AssistantSession { id: session }
    function initTestCase() {
        tryVerify(() => session.uiLoaded, 5000)
        compare(session.models.length, 1)
        compare(session.ui.robot_style, "rivet")
    }
    function init() {
        session.newChat()
    }
    function test_approval() {
        verify(session.ask("Save a preference"))
        tryCompare(session, "pendingApprovals", 1)
        const entry = session.entries.get(1)
        compare(entry.kind, "approval")
        verify(!entry.canRemember)
        session.answerApproval(entry.approvalId, "allow", false)
        tryCompare(session, "busy", false)
        compare(session.entries.get(1).stage, "ok")
        compare(session.entries.get(2).text, "First café ✓")
    }
    function test_history() {
        session.chatModel = "Demo"
        verify(session.ask("Hello"))
        tryVerify(() => session.entries.count === 2 && session.entries.get(1).text === "First ", 4000)
        verify(session.busy)
        tryCompare(session, "busy", false)
        const id = session.conversationId
        verify(id.length > 0)
        compare(session.entries.get(1).text, "First café ✓")
        tryVerify(() => session.history.some(c => c.id === id))
        session.saveChatDraft(id, "draft text")
        session.newChat()
        compare(session.entries.count, 0)
        session.openConversation(id)
        tryCompare(session, "conversationId", id)
        compare(session.chatModel, "Demo")
        compare(session.chatDrafts[id], "draft text")
        compare(session.entries.get(1).text, "First café ✓")
        verify(session.ask("Continue"))
        tryCompare(session, "busy", false)
        compare(session.entries.get(3).text, "First follow-up ✓")
        session.deleteConversation(id)
        tryVerify(() => session.history.every(c => c.id !== id))
        compare(session.conversationId, "")
    }
    function test_suggestions() {
        verify(session.ask("Offer choices"))
        tryCompare(session, "busy", false)
        compare(JSON.parse(session.entries.get(1).card).choices[1], "Amber")
    }
    function test_webSearch() {
        let result = null
        session.request("GET", "/search/web?q=example", null, data => result = data, error => result = error)
        tryVerify(() => result !== null)
        verify(result.ok, result.error || "")
        compare(result.hits[0].location, "https://example.invalid/result")
    }
    function test_setup() {
        let result = null
        const done = data => result = data
        session.request("GET", "/settings", null, done, done)
        tryVerify(() => result !== null)
        const address = result.settings.models.Demo.base_url
        result = null
        session.request("POST", "/models/probe", {base_url: address}, done, done)
        tryVerify(() => result !== null)
        compare(result.models[0].id, "demo")
        compare(result.models[0].context_window, 32768)
        result = null
        session.request("POST", "/models/use", {base_url: address, model: "unavailable"}, done, done)
        tryVerify(() => result !== null)
        compare(result.ok, false)
        result = null
        session.request("POST", "/models/use", {base_url: address, model: "demo"}, done, done)
        tryVerify(() => result !== null)
        verify(result.ok, result.error || "")
        compare(result.passed, true)
        compare(result.results.length, 6)
        compare(result.settings.models.Demo.routing_profile.tools, "verified")
        compare(result.settings.model_order.length, 1)
    }
    function test_incomplete_reply() {
        const detail = "The provider stopped this reply."
        session.replay([{type:"text_delta", text:"First half"},
                        {type:"done", stop:"length", incomplete:true, message:detail}])
        compare(session.entries.get(0).text, "First half")
        compare(session.entries.get(1).kind, "notice")
        compare(session.entries.get(1).text, detail)
    }
    function test_stop() {
        verify(session.ask("Stop me"))
        tryVerify(() => session.conversationId !== "" && session.entries.count > 1)
        session.cancel()
        compare(session.busy, false)
        compare(session.entries.get(session.entries.count - 1).text, "Stopped")
    }
    function test_cancelled_tool_outcome_is_visible_on_replay() {
        const detail = "Check the outcome before retrying."
        session.replay([{type:"tool_call", name:"save_routine", id:"one"},
                        {type:"done", stop:"cancelled", unconfirmed_call_id:"one", message:detail}])
        compare(session.entries.get(0).stage, "cancelled")
        compare(session.entries.get(1).text, detail)
        session.replay([{type:"tool_call", name:"save_routine", id:"two"},
                        {type:"tool_result", name:"save_routine", id:"two", ok:true},
                        {type:"done", stop:"cancelled"}])
        compare(session.entries.get(0).stage, "ok")
        compare(session.entries.get(1).text, "Stopped")
    }
}
