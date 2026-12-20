// SPDX-License-Identifier: MIT
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 800
    height: 800
    QtObject {
        id: page
        property var effectiveFolders: ({})
        property var settings: ({ folders: {}, history_days: 0, ui: { robot_style: "orbit" } })
        property string message: ""
        property var entries: []
        property var client: page
        function request(method, path, body, success, failure) {
            if (path === "/conversations") success({ conversations: entries.slice(0, 200) })
            else if (path === "/conversations?kind=chat") success({ conversations: entries.filter(item => item.kind !== "pictures") })
            else failure({ error: "Unexpected request" })
        }
        function report(text) { message = text }
    }
    Happy.SetupHistory { id: history; page: pageObject; width: 780 }
    property var pageObject: page

    TestCase {
        name: "HistoryExport"
        when: windowShown
        function test_pictureOnlyAndMixed() {
            const picture = { id: "pic1", kind: "pictures", title: "Picture", updated: 1 }
            page.entries = [picture]
            history.chooseExport()
            compare(history.exportChoices.length, 0)
            verify(page.message.includes("text chats"))
            page.entries = [picture, {id: "chat1", title: "Chat", updated: 1}]
            history.chooseExport()
            compare(history.exportChoices.length, 2)
            compare(history.exportChoices[0].id, "chat1")
            verify(history.exportChoices[1].all)
            verify(history.exportChoices[1].label.includes("text chats"))
            page.entries = Array(200).fill(picture).concat([{id: "older", title: "Older chat", updated: 0}])
            history.chooseExport()
            compare(history.exportChoices.length, 2)
            compare(history.exportChoices[0].id, "older")
            verify(!history.exportBusy)
        }
    }
}
