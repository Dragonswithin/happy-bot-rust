import QtQuick
import QtTest
import "../ui" as Happy

Item {
    id: fixture
    width: 940
    height: 740
    Happy.AssistantSession { id: session }
    Happy.AssistantPage { id: page; session: session }
    TestCase {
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
        function test_clickChoice() {
            page.ask("Offer choices")
            tryCompare(session, "busy", false, 6000)
            tryVerify(() => !!findChild(page, "choice-1"))
            const amber = findChild(page, "choice-1")
            verify(amber.enabled && amber.visible)
            mouseClick(amber)
            tryCompare(session.entries, "count", 4, 5000)
            tryCompare(session, "busy", false)
            compare(session.entries.get(2).text, "Amber")
            compare(session.entries.get(3).text, "First follow-up ✓")
        }
        function test_transcript() {
            page.ask("Hello from the window")
            tryCompare(session, "busy", false, 6000)
            compare(session.entries.get(1).text, "First café ✓")
            verify(!page.welcomeVisible)
            verify(page.conversationVisible)
            const handle = findChild(page, "drawerHandle")
            mouseClick(handle)
            tryCompare(page, "sidebarVisible", true)
            keyClick(Qt.Key_Escape)
            tryCompare(page, "sidebarVisible", false)
        }
    }
}
