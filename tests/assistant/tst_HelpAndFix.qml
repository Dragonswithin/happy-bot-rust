// Drive "Fix selected text" and the Help screenshot draft through the real
// session against the isolated Rust daemon. smoke.sh puts fake wl-paste,
// wl-copy and spectacle first on PATH, and the private bus has no KWin or
// portal, so the noted window is empty and nothing is ever pasted or typed.
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 640
    height: 480
    Happy.AssistantSession { id: session }
    SignalSpy { id: replaceFailed; target: session.selectionFix; signalName: "replaceFailed" }
    TestCase {
        name: "HelpAndFix"
        when: windowShown
        function initTestCase() {
            tryVerify(() => session.uiLoaded, 7000)
        }
        function test_fixSelectedText() {
            const fix = session.selectionFix
            session.startFixing(true)
            tryVerify(() => fix.fixing && fix.fixing.loading !== true, 6000)
            compare(fix.fixing.text, "teh selected text.")
            compare(fix.fixing.window, "")
            compare(fix.fixing.terminal, false)
            fix.rewrite("fix", "")
            verify(fix.busy)
            tryCompare(fix, "busy", false, 8000)
            compare(fix.problem, "")
            compare(fix.result, "First café ✓")
            compare(fix.model, "Demo")
            compare(fix.replaces, true)
            // No window was noted, so the daemon refuses before touching the keyboard.
            fix.replace()
            tryCompare(replaceFailed, "count", 1, 6000)
            verify(fix.problem.indexOf("which window") >= 0, fix.problem)
            verify(fix.fixing !== null)
            fix.stop()
            compare(fix.fixing, null)
        }
        function test_helpScreenshotDraft() {
            session.captureForHelp()
            verify(session.capturing)
            tryVerify(() => session.helpDraft && session.helpDraft.loading !== true, 8000)
            const draft = session.helpDraft
            compare(draft.problem, "", JSON.stringify(draft))
            verify(/^[0-9a-f]{32}$/.test(draft.id), draft.id)
            verify(draft.url.startsWith("file:///") && draft.url.endsWith(draft.id + ".png"), draft.url)
            compare(draft.models, [])
            compare(draft.textModels, ["Demo"])
            compare(draft.visionModels, [])
            compare(session.helpScreenshotShareable, false)
            session.editHelp("crop", [0, 0, 0.5, 0.5])
            tryCompare(session, "helpAction", "", 6000)
            compare(session.helpEditProblem, "")
            verify(session.helpDraft.id !== draft.id)
            compare(session.helpDraft.cropped, true)
            compare(session.helpDraft.previous, draft)
            session.editHelp("point", [2, 0])
            tryCompare(session, "helpAction", "", 6000)
            compare(session.helpEditProblem, "Select a point or area inside the screenshot.")
            session.dismissHelpDraft()
            compare(session.helpDraft, null)
        }
    }
}
