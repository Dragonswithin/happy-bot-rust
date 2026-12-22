// SPDX-License-Identifier: MIT
// PhoneSetup.qml, the "Phone access" settings page: the switch, the pairing from the code to the
// confirmed words, permissions that rest on each other, the folders a phone may save into, and removal in two presses. Runs in a mascot
// look and in Native. The daemon is a fake `client` whose long poll answers when the test says so.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    id: root
    width: 760
    height: 1600
    property var controlAppearance: ({robot_mascot: true, robot_style: "sprig"})

    QtObject {
        id: store
        property var sent: []
        property var waiting: null
        property var view: ({ok: true, revision: "1", enabled: false, state: "off", problem: "", paused_until: 0,
            port: 47800, addresses: [], computer: "Study", firewall: null, phones: [], pairing: null})
        property var client: ({request: function(method, path, body, ok, fail) {
            if (method === "GET" && path === "/phones") { ok(store.view); return null; }
            // Like the daemon: a revision that has already passed is answered at once.
            if (method === "GET" && !path.endsWith("=" + store.view.revision)) { ok(store.view); return null; }
            if (method === "GET") { store.waiting = ok; return {abort: function() { store.waiting = null; }}; }
            store.sent = store.sent.concat([{path, body}]);
            if (body.port === 5000) { fail({error: "Another program uses port 5000."}); return null; }
            if (ok) ok(store.view);
            return null;
        }})
        function change(fields) {
            view = Object.assign({}, view, fields, {revision: String(Number(view.revision) + 1)});
            const answer = waiting;
            waiting = null;
            if (answer) answer(view);
        }
    }
    HappyBot.PhoneSetup { id: setup; width: parent.width; page: store }

    function last() { return store.sent[store.sent.length - 1]; }

    TestCase {
        name: "PhoneSetup"
        when: windowShown
        function part(name) { return findChild(setup, name); }

        function test_whole_way_in_both_looks_data() {
            return [{tag: "mascot", mascot: true}, {tag: "native", mascot: false}];
        }
        function test_whole_way_in_both_looks(data) {
            root.controlAppearance = {robot_mascot: data.mascot, robot_style: "sprig"};
            store.change({enabled: false, state: "off", phones: [], pairing: null, firewall: null});
            tryCompare(part("phonesEnabled"), "checked", false);
            verify(!part("phonesPair").visible);
            verify(!part("phonesNetwork").visible);
            mouseClick(part("phonesEnabled"));
            compare([last().path, last().body.enabled], ["/phones", true]);
            store.change({enabled: true, state: "on", addresses: ["192.0.2.5"],
                          firewall: {name: "UFW", command: "sudo ufw allow 47800/tcp"}});
            tryVerify(() => part("phonesPair").visible);
            compare(part("phonesFirewall").text, "sudo ufw allow 47800/tcp");

            waitForRendering(setup);
            mouseClick(part("phonesPair"));
            compare(last().path, "/phones/pair");
            store.change({pairing: {state: "open", code: "K7QM-2XRD", qr: ["101", "010", "111"], uri: "x", seconds: 300}});
            tryVerify(() => part("phonesCode").visible);
            compare(part("phonesLetters").text, "K7QM-2XRD");
            verify(part("phonesPicture").width > 30);
            store.change({pairing: {state: "waiting", name: "<b>Pocket</b>", model: "M", words: ["acorn", "river", "lamp", "stone"], seconds: 200}});
            tryVerify(() => part("phonesConfirm").visible);
            verify(!part("phonesCode").visible);
            compare(part("phonesWords").text, "acorn   river   lamp   stone");
            waitForRendering(setup);
            mouseClick(part("phonesAccept"));
            compare([last().path, last().body.accept], ["/phones/pair/answer", true]);
            store.change({pairing: {state: "done", id: "ab"}, phones: [{id: "ab", name: "Pocket", model: "M", added: 1, seen: 0,
                app: "1", connected: false, permissions: {chat: true, approve: true, danger: false, tools: true},
                read_folders: [], write_folders: ["/home/user/Downloads"]}]});
            tryVerify(() => part("phone-ab") !== null);
            verify(part("phonesOutcome").text.startsWith("Paired"));

            // Taking chat away takes what rests on it as well.
            waitForRendering(setup);
            mouseClick(part("phone-chat"));
            compare(last().body, {id: "ab", permissions: {chat: false, approve: false, danger: false}});
            compare(part("phone-chat").checked, true, "shows what the daemon says until it changes");

            // Folders: a chosen one is added to the list, a repeated one changes nothing.
            const saves = part("phoneSaves");
            verify(!findChild(saves, "phoneNoFolders").visible);
            saves.add("/home/user/Scans");
            compare(last(), {path: "/phones/update", body: {id: "ab", write_folders: ["/home/user/Downloads", "/home/user/Scans"]}});
            const before = store.sent.length;
            saves.add("/home/user/Downloads");
            compare(store.sent.length, before);
            mouseClick(findChild(saves, "phoneFolderRemove"));
            compare(last().body, {id: "ab", write_folders: []});

            const asked = store.sent.length;
            mouseClick(part("phoneRemove"));
            compare(store.sent.length, asked, "one press only asks");
            waitForRendering(setup);
            mouseClick(part("phoneRemove"));
            compare(last(), {path: "/phones/remove", body: {id: "ab"}});
        }
        function test_a_refused_port_shows_why() {
            store.change({enabled: true, state: "on"});
            part("phonesPort").value = 5000;
            tryVerify(() => part("phonesPortSave").visible);
            waitForRendering(setup);
            mouseClick(part("phonesPortSave"));
            compare(part("phonesProblem").message, "Another program uses port 5000.");
        }
    }
}
