// Drive AssistantPage.qml and its session against the isolated Rust daemon:
// calculations in the finder and on the start screen, the calendar and world
// clocks, a model's choice buttons, web results and pinned sites, the quick
// settings, tasks, the message length limit and a chat. model.py answers for
// the model and the web search, and smoke.sh supplies a fake wpctl.
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    id: fixture
    width: 940
    height: 740
    Happy.AssistantSession { id: session }
    Happy.AssistantPage { id: page; session: session }
    AssistantTestCase {
        name: "AssistantPage"
        when: windowShown
        function initTestCase() {
            tryVerify(() => session.uiLoaded && page.welcomeVisible, 7000)
            compare(page.robotStyle, "rivet")
            compare(page.nativeLook, false)
            verify(findChild(page, "attachFiles").enabled)
            verify(findChild(page, "drawerHandle").enabled)
        }
        function init() {
            session.newChat()
            page.setInput("")
            page.takeFocus()
        }
        function test_calculate() {
            session.startFinding("calculate")
            page.setInput("2+2*3")
            page.acceptField()
            tryVerify(() => session.recentAnswers.length === 1)
            compare(session.recentAnswers[0].title, "= 8")
            compare(session.recentAnswers[0].action.target, "8")
            compare(session.hits.length, 1)
            page.setInput("euro sign")
            page.acceptField()
            tryVerify(() => session.recentAnswers.length === 2)
            compare(session.recentAnswers[0].glyph, "€")
            compare(session.recentAnswers[0].action.type, "character")
            page.acceptField()
            compare(session.recentAnswers.length, 2)
            compare(session.entries.count, 0)
            session.stopFinding()
        }
        function test_homeAnswer() {
            page.setInput("10 days ago")
            const panel = findChild(page, "startMatchPanel")
            tryCompare(panel, "shown", true)
            verify(page.welcomeVisible)
            compare(panel.answers.length, 1)
            page.setInput("6*7")
            tryVerify(() => panel.answers[0]?.title === "= 42")
            panel.answerChosen(panel.answers[0])
            compare(session.recentAnswers[0].action.target, "42")
            tryVerify(() => findChild(page, "assistantSearchField").canPaste)
            page.acceptField()
            tryCompare(session, "finder", "calculate")
            tryCompare(session, "searching", false)
            compare(session.hits[0].title, "= 42")
            compare(session.entries.count, 0)
            session.stopFinding()
        }
        function test_filesInAnAnswerOpen() {
            verify(session.ask("List two files"))
            tryCompare(session, "busy", false)
            tryVerify(() => !!findChild(page, "answerFile-1"))
            const row = findChild(page, "answerFile-1")
            verify(row.path.endsWith("/Documents/Café 100% #1.txt"), row.path)
            clickWhenSettled(row)
            let recent = []
            tryVerify(() => {
                session.request("GET", "/quick/recent", null, data => recent = data.results, () => {})
                return recent.some(hit => hit.location === row.path)
            })
            compare(session.searchError, "")
        }
        function test_calendar() {
            session.showCalendar()
            tryCompare(page, "calendarVisible", true)
            tryCompare(findChild(page, "calendarNotSetUp"), "visible", true)
            const city = findChild(page, "worldClockCity")
            city.text = "Tokyo"
            city.accepted()
            tryVerify(() => !!findChild(page, "worldClock-0"))
            compare(findChild(page, "worldClock-0").modelData.zone, "Asia/Tokyo")
            tryCompare(city, "text", "")
            session.stopFinding()
        }
        function test_clickChoice() {
            page.ask("Offer choices")
            tryCompare(session, "busy", false, 6000)
            tryVerify(() => !!findChild(page, "choice-1"))
            const amber = findChild(page, "choice-1")
            tryVerify(() => amber.enabled && amber.visible && amber.width > 0 && amber.height > 0)
            clickWhenSettled(amber)
            tryCompare(session.entries, "count", 4, 5000)
            tryCompare(session, "busy", false)
            compare(session.entries.get(2).text, "Amber")
            compare(session.entries.get(3).text, "First follow-up ✓")
        }
        function test_webFinder() {
            page.setInput("example.org")
            page.acceptField()
            tryCompare(session, "finder", "web")
            tryCompare(session, "searching", false)
            compare(session.hits[0].source, "web")
            compare(session.hits[0].kind, "link")
            compare(Happy.Look.hitIcon(session.hits[0]), "internet-web-browser")
            compare(session.hits[0].site_host, "example.invalid")
            compare(session.entries.count, 0)
            session.changeWebSite(session.hits[0].location, "pin")
            tryVerify(() => session.webStartData.sites?.length === 1)
            compare(session.webStartData.sites[0].location, "https://example.invalid/")
            session.rememberWebSearch("A Test")
            page.setInput("")
            tryCompare(page, "webStartVisible", true)
            tryVerify(() => !!findChild(page, "webSite-example.invalid"))
            page.moveInField(1)
            compare(page.webStartIndex, 0)
            session.stopFinding()
        }
        function test_quickSettings() {
            session.showQuickSettings()
            tryCompare(page, "quickSettingsVisible", true)
            const volume = findChild(page, "quickVolume")
            tryCompare(volume, "value", 42)
            const mute = findChild(page, "quickMute")
            verify(mute.visible && mute.enabled && !mute.checked)
            const controls = findChild(page, "assistantQuickSettings")
            tryVerify(() => mute.width > 0 && mute.height > 0 && controls.state.volume?.percent === 42)
            clickWhenSettled(mute)
            tryVerify(() => !controls.writes && controls.state.volume?.muted === true)
            tryCompare(mute, "checked", true)
            const original = session.ui
            session.ui = Object.assign({}, original, { robot_mascot: false })
            tryCompare(page, "nativeLook", true)
            verify(mute.checked)
            compare(findChild(page, "quickSettingsProblem").visible, false)
            session.ui = original
            session.stopFinding()
            tryCompare(page, "quickSettingsVisible", false)
        }
        function test_tasks() {
            session.showTasks()
            const tasks = findChild(page, "assistantTasks")
            tryCompare(tasks, "visible", true)
            tasks.edit(null)
            const title = findChild(tasks, "taskTitle")
            tryCompare(title, "activeFocus", true)
            title.text = "Pick up parts"
            keyClick(Qt.Key_Return)
            tryVerify(() => !tasks.busy && tasks.tasks.length === 1)
            verify(!tasks.draft)
            const id = tasks.tasks[0].id
            const done = findChild(tasks, "taskDone-" + id)
            verify(done.visible && !done.checked)
            clickWhenSettled(done)
            tryVerify(() => !tasks.busy && tasks.tasks[0].done)
            session.stopFinding()
            session.showTasks()
            tryVerify(() => tasks.tasks[0].done && tasks.tasks[0].id === id)
            session.stopFinding()
        }
        function test_messageLimitKeepsDraft() {
            const allowed = "🦀".repeat(19999) + "!"
            verify(session.messageFits(allowed))
            const over = allowed + "?"
            page.setInput(over)
            page.ask(over)
            compare(page.inputText.length, over.length)
            verify(page.inputText === over)
            compare(session.busy, false)
            compare(session.entries.count, 0)
            verify(session.messageError.includes("20,000"))
            tryCompare(findChild(page, "attachmentMessage"), "visible", true)
            page.setInput("shorter")
            compare(session.messageError, "")
            page.setInput("")
            page.ask(over)
            verify(page.inputText === over)
            verify(session.messageError.includes("20,000"))
        }
        function test_transcript() {
            page.ask("Hello from the window")
            tryCompare(session, "busy", false, 6000)
            compare(session.entries.get(1).text, "First café ✓")
            verify(!page.welcomeVisible)
            verify(page.conversationVisible)
            const handle = findChild(page, "drawerHandle")
            clickWhenSettled(handle)
            tryCompare(page, "sidebarVisible", true)
            keyClick(Qt.Key_Escape)
            tryCompare(page, "sidebarVisible", false)
        }
    }
}
