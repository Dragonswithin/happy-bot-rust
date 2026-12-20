// SPDX-License-Identifier: MIT
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 900
    height: 760
    Happy.AssistantSession { id: session; autoConnect: false }
    Happy.AssistantPage { id: page; session: session; shown: false }

    TestCase {
        name: "UpdateGuard"
        when: windowShown
        function test_hiddenWork() {
            verify(!page.holdsUpdate)
            page.setInput("unsent")
            verify(page.updateGuard.needed)
            page.clearInput()
            session.saveChatDraft("parked", "some notes")
            verify(page.holdsUpdate)
            session.saveChatDraft("parked", "")
            verify(!page.holdsUpdate)
            session.setStaged("parked", [{kind: "file"}])
            verify(page.holdsUpdate)
            session.setStaged("parked", [])
            verify(!page.holdsUpdate)
            const picture = findChild(page, "pictureDescription")
            picture.text = "unsent picture request"
            verify(page.holdsUpdate)
            picture.text = ""
            verify(!page.holdsUpdate)
            session.listening = true
            verify(page.holdsUpdate)
            session.listening = false
            verify(!page.holdsUpdate)
            page.shown = true
            verify(page.updateGuard.needed)
            page.shown = false
            verify(!page.holdsUpdate)
        }
    }
}
