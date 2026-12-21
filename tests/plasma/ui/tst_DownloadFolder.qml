// SPDX-License-Identifier: MIT
// DownloadFolder.qml: the large-downloads folder line on the wizard's download steps. A folder is checked before anything
// changes (a refused one says why; a warned one asks first), "Use this folder" starts the move, its
// progress shows until it ends, and the owner is told to reload. The daemon is a fake `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 640
    height: 700
    function i18n(text) { return text }

    QtObject {
        id: store
        property var settings: ({ui: {}})
        property int reloads: 0
        property var asked: []
        property var moveState: ({state: "idle"})
        property var client: ({request: function(method, path, body, ok, fail) {
            store.asked = store.asked.concat([method + " " + path + (body && body.folder !== undefined ? " " + body.folder : "")]);
            const info = {ok: true, folder: "", default_folder: "/home/user/.local/share/happy-bot", free: 300e9,
                          warning: "", used_bytes: 22e9, move: store.moveState};
            if (method === "GET" && path === "/storage") ok(info);
            else if (path === "/storage/check" && body.folder === "/home/user/Nextcloud")
                ok({ok: false, folder: body.folder, free: 0, problem: "uploaded by a sync client", warning: ""});
            else if (path === "/storage/check")
                ok({ok: true, folder: body.folder, free: 900e9, problem: "", warning: "This is a removable drive."});
            else if (method === "POST" && path === "/storage") {
                store.moveState = {state: "moving", done_bytes: 0, total_bytes: 22e9};
                ok({ok: true, move: store.moveState});
            } else fail({error: "not faked"});
        }})
        function reload() { reloads += 1 }
    }

    Column {
        width: parent.width
        HappyBot.DownloadFolder { id: full; width: parent.width; page: store }
    }
    SignalSpy { id: moved; target: full; signalName: "moved" }

    TestCase {
        name: "DownloadFolder"
        when: windowShown

        function init() {
            store.asked = [];
        }

        function test_the_line_says_where_and_how_much_room() {
            verify(findChild(full, "downloadFolderLine").visible);
            compare(full.shownFolder, "/home/user/.local/share/happy-bot");
            compare(full.gigabytes(300e9), 300);
            verify(!findChild(full, "defaultDownloadFolder").visible);  // already Happy Bot's own folder
            full.info = Object.assign({}, full.info, {folder: "/data/big"});
            verify(findChild(full, "defaultDownloadFolder").visible);
            full.refresh();
        }

        function test_a_refused_folder_says_why_and_changes_nothing() {
            full.check("/home/user/Nextcloud");
            verify(!full.pending);
            compare(full.failure, "uploaded by a sync client");
            verify(findChild(full, "downloadFolderProblem").visible);
            verify(!store.asked.some(entry => entry.startsWith("POST /storage /")));
            full.failure = "";
        }

        function test_a_chosen_folder_asks_first_then_moves_and_reports() {
            full.check("/run/media/user/Big");
            verify(!!full.pending);
            verify(findChild(full, "downloadFolderConfirm").visible);
            compare(full.pending.warning, "This is a removable drive.");
            verify(!store.asked.some(entry => entry.startsWith("POST /storage /")));  // nothing changes until asked
            mouseClick(findChild(full, "useDownloadFolder"));
            verify(store.asked.includes("POST /storage /run/media/user/Big"));
            verify(!full.pending);
            verify(full.moving);
            store.moveState = {state: "done", done_bytes: 22e9, total_bytes: 22e9, message: "Large downloads now go to /run/media/user/Big."};
            tryVerify(() => !full.moving, 3000);  // read again each second while moving
            compare(moved.count, 1);
            compare(store.reloads, 1);
            verify(findChild(full, "downloadFolderResult").visible);
            store.moveState = {state: "idle"};
        }
    }
}
