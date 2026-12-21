// SPDX-License-Identifier: MIT
// PhotoSetup.qml, the wizard's Photo search step: an Immich found on this computer is offered with its
// address and library folder filled in; "Use this Immich" waits for a passing test; "Set up Immich for me"
// asks for the account and folders and follows the setup to the end; "Search my picture folders" turns on
// Happy Bot's own photo search for the chosen folders and follows its reading; Turn off turns it off. The
// daemon is a fake `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 1200
    function i18n(text, value) { return value === undefined ? text : String(text).replace("%1", value); }

    QtObject {
        id: store
        property var settings: ({ui: {}, photos: {enabled: false}})
        property var sent: []
        property bool on: false
        property string source: "immich"
        property var folders: []
        property string indexState: "idle"
        property string setupState: "idle"
        property int reloads: 0
        property var client: ({request: function(method, path, body, ok, fail) {
            store.sent = store.sent.concat([{method, path, body}]);
            if (method === "GET" && path === "/photos")
                ok({enabled: store.on, source: store.source, folders: store.folders,
                    index: {state: store.indexState, photos: 1234, message: ""},
                    url: store.on ? "http://127.0.0.1:2283" : "", has_key: store.on,
                    found: store.on ? null : {url: "http://127.0.0.1:2283", version: "3.4.2", library_folder: "/srv/immich/library"},
                    readiness: {ok: true, problem: ""}, immich: {installed: false}, setup: {state: "idle", message: ""}});
            else if (path === "/photos/check") ok({version: "3.4.2", sample: []});
            else if (method === "POST" && path === "/photos") {
                store.on = body.enabled !== false;
                if (body.source === "folders") { store.source = "folders"; store.folders = body.folders; store.indexState = "reading"; }
                ok({enabled: store.on, source: store.source, folders: store.folders, url: "http://127.0.0.1:2283",
                    index: {state: store.indexState, photos: 1234, message: ""}, readiness: {ok: true}, immich: {installed: false}});
            } else if (method === "POST" && path === "/photos/immich") {
                store.setupState = "working";
                ok({state: "working", message: "Downloading Immich…"});
            } else if (method === "GET" && path === "/photos/immich") ok({state: store.setupState, message: "Done"});
            else fail({error: "not faked"});
        }})
        function reload() { reloads += 1 }
    }

    HappyBot.PhotoSetup { id: step; width: parent.width; page: store }
    SignalSpy { id: configured; target: step; signalName: "configured" }
    SignalSpy { id: turnedOff; target: step; signalName: "turnedOff" }

    TestCase {
        name: "PhotoSetup"
        when: windowShown

        function test_searching_picture_folders_turns_on_and_follows_the_reading() {
            store.on = false;
            store.source = "immich";
            step.load();
            configured.clear();
            tryVerify(() => findChild(step, "searchFolders").visible);
            mouseClick(findChild(step, "searchFolders"));
            verify(findChild(step, "foldersForm").visible);
            step.pictures = ["/home/ken/Pictures", "/srv/photos"];
            const use = findChild(step, "useFolders");
            verify(use.enabled);
            mouseClick(use);
            compare(store.sent[store.sent.length - 1].body, {source: "folders", folders: ["/home/ken/Pictures", "/srv/photos"]});
            compare(configured.count, 1);
            verify(findChild(step, "photosOn").visible);
            verify(step.reading);
            verify(findChild(step, "photoIndexProgress").visible);
            store.indexState = "done";
            tryVerify(() => !step.reading, 5000);  // polled until the reading finishes
            step.pictures = [];
            mouseClick(findChild(step, "changePhotos"));  // Change… reopens the folders, filled in
            verify(findChild(step, "foldersForm").visible);
            compare(step.pictures, ["/home/ken/Pictures", "/srv/photos"]);
            step.mode = "";
            mouseClick(findChild(step, "turnOffPhotos"));
            store.source = "immich";
            store.folders = [];
            store.indexState = "idle";
        }

        function test_a_found_immich_is_connected_after_a_passing_test() {
            tryVerify(() => findChild(step, "useFoundImmich").visible);
            verify(findChild(step, "installImmich").enabled);
            mouseClick(findChild(step, "useFoundImmich"));
            compare(findChild(step, "immichAddress").text, "http://127.0.0.1:2283");
            compare(findChild(step, "immichLibraryFolder").text, "/srv/immich/library");
            const use = findChild(step, "useImmich");
            verify(!use.enabled);  // not before a test passes
            findChild(step, "immichKey").text = "secret";
            mouseClick(findChild(step, "testImmich"));
            const checked = store.sent[store.sent.length - 1];
            compare([checked.path, checked.body.api_key, checked.body.sample], ["/photos/check", "secret", true]);
            verify(use.enabled);
            mouseClick(use);
            compare(store.sent[store.sent.length - 1].body.library_folder, "/srv/immich/library");
            compare(configured.count, 1);
            verify(findChild(step, "photosOn").visible);
            mouseClick(findChild(step, "turnOffPhotos"));
            compare(store.sent[store.sent.length - 1].body, {enabled: false});
            compare(turnedOff.count, 1);
        }

        function test_setting_up_immich_follows_the_setup_to_the_end() {
            store.on = false;
            step.load();
            configured.clear();
            tryVerify(() => findChild(step, "installImmich").visible);
            mouseClick(findChild(step, "installImmich"));
            const start = findChild(step, "startImmichSetup");
            verify(!start.enabled);  // the account is needed first
            findChild(step, "immichName").text = "Ken";
            findChild(step, "immichEmail").text = "ken@example.org";
            findChild(step, "immichPassword").text = "a long password";
            verify(start.enabled);
            step.pictures = ["/home/ken/Pictures"];
            mouseClick(start);
            const sent = store.sent[store.sent.length - 1];
            compare([sent.path, sent.body.email, sent.body.pictures[0]], ["/photos/immich", "ken@example.org", "/home/ken/Pictures"]);
            verify(step.working);
            store.setupState = "done";
            tryCompare(configured, "count", 1, 5000);
            verify(!step.working);
        }
    }
}
