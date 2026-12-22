// Drive the shared storage control against the isolated Rust daemon: read the
// picture folder, refuse a private destination, then move existing files.
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 640
    height: 480
    QtObject {
        id: store
        property int reloads: 0
        readonly property var client: Happy.DaemonClient {}
        function reload() { reloads++ }
    }
    Happy.DownloadFolder {
        id: folder
        width: 600
        page: store
        kind: "pictures"
    }
    SignalSpy { id: moved; target: folder; signalName: "moved" }
    AssistantTestCase {
        name: "StorageMove"
        when: windowShown
        function test_move() {
            tryVerify(() => !!folder.info, 6000)
            const fallback = folder.info.default_folder
            verify(fallback.endsWith("/data/happy-bot/features/pictures"), fallback)
            const data = fallback.replace(/\/features\/pictures$/, "")
            compare(folder.shownFolder, fallback)
            verify(findChild(folder, "downloadFolderLine").text.indexOf("features/pictures") >= 0)
            verify(folder.info.used_bytes > 0)

            folder.check(data + "/inside")
            tryVerify(() => !folder.changing)
            verify(folder.failure.indexOf("private") >= 0, folder.failure)
            compare(folder.pending, null)

            const drive = data.replace(/data\/happy-bot$/, "home/drive")
            folder.check(drive)
            tryVerify(() => !!folder.pending, 4000)
            compare(folder.pending.folder, drive)
            const use = findChild(folder, "useDownloadFolder")
            tryVerify(() => use.visible && use.enabled)
            clickWhenSettled(use)
            tryVerify(() => moved.count === 1, 8000)
            tryCompare(folder, "moving", false)
            compare(folder.info.folder, drive)
            compare(folder.shownFolder, drive + "/pictures")
            verify(folder.result.indexOf("was moved") >= 0, folder.result)
            verify(findChild(folder, "downloadFolderResult").visible)
            verify(store.reloads >= 1)
        }
    }
}
