import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 620
    height: 580
    QtObject {
        id: client
        property var reads: []
        property var writes: []
        function request(method, path, data, success, failed) {
            const item = { data, success, failed }
            if (method === "GET") reads.push(item)
            else writes.push(item)
        }
    }
    Happy.QuickSettings { id: settings; width: parent.width; session: client }
    TestCase {
        name: "QuickSettingsRefresh"
        when: windowShown
        function test_oldReadCannotReplaceNewUserSelection() {
            settings.load()
            const read = client.reads[client.reads.length - 1]
            settings.change("mute", true)
            compare(settings.writes, 1)
            client.writes[0].success({volume:{percent:42,muted:true}})
            compare(settings.writes, 0)
            read.success({volume:{percent:42,muted:false}})
            compare(settings.state.volume.muted, true)
            compare(findChild(settings,"quickMute").checked, true)
            compare(findChild(settings,"quickBrightness").visible, false)
        }
    }
}
