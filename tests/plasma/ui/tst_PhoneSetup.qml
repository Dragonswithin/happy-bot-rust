// SPDX-License-Identifier: MIT
// PhoneSetup.qml, the "Phone access" settings page: the switch, the pairing from the code to the
// confirmed words, permissions that rest on each other, the folders a phone may save into and read, removal
// in two presses, and the two ways in from outside (PhoneAway.qml). Runs in a mascot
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
            // A test of a way in answers with its steps beside the view.
            const steps = store.steps;
            if (ok) ok(steps ? Object.assign({test: {ok: steps.every(s => s.ok), steps}}, store.view) : store.view);
            return null;
        }})
        property var steps: null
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

            // Reading is a list of its own, and empty for a new phone.
            const reads = part("phoneReads");
            verify(findChild(reads, "phoneNoFolders").visible);
            reads.add("/home/user/Scans");
            compare(last(), {path: "/phones/update", body: {id: "ab", read_folders: ["/home/user/Scans"]}});

            const asked = store.sent.length;
            mouseClick(part("phoneRemove"));
            compare(store.sent.length, asked, "one press only asks");
            waitForRendering(setup);
            mouseClick(part("phoneRemove"));
            compare(last(), {path: "/phones/remove", body: {id: "ab"}});
        }
        function press(name) { waitForRendering(setup); mouseClick(part(name)); }
        function test_ways_in_from_outside_data() { return test_whole_way_in_both_looks_data(); }
        function test_ways_in_from_outside(data) {
            root.controlAppearance = {robot_mascot: data.mascot, robot_style: "sprig"};
            store.change({enabled: true, state: "on", phones: [], pairing: null, away: {address: "", relay: null}});
            tryVerify(() => part("phonesAway").visible);
            verify(!part("awayAddress").visible && !part("awayCode").visible);

            // A relay that fails a step is not kept, and its code stays for another try.
            press("awayRelay");
            tryVerify(() => part("awayCode").visible);
            verify(!part("awayRelayKeep").enabled);
            part("awayCode").text = "https://relay.example.org/#v=1&k=secret";
            store.steps = [{name: "Reach the relay", ok: false, detail: "The relay cannot be reached."}];
            press("awayRelayKeep");
            compare(last(), {path: "/phones/relay", body: {code: "https://relay.example.org/#v=1&k=secret"}});
            verify(part("awayOutcome").text.startsWith("Not every step"));
            compare(part("awayStep").Accessible.name, "Did not work: Reach the relay. The relay cannot be reached.");
            verify(part("awayCode").text.length > 0);

            // One that works is shown, and the secret leaves the page.
            store.steps = [{name: "Reach the relay", ok: true, detail: "Version 1 answers."}];
            press("awayRelayKeep");
            store.change({away: {address: "", relay: {address: "https://relay.example.org", state: "connected", problem: ""}}});
            tryVerify(() => part("awayRelayNow").visible);
            compare(part("awayRelayNow").text, "Your relay: relay.example.org\nConnected");
            compare(part("awayCode").text, "");
            verify(!part("awayCode").visible);
            store.change({away: {address: "", relay: {address: "https://relay.example.org", state: "failed", problem: "The relay no longer answers."}}});
            tryVerify(() => part("awayRelayNow").text.endsWith("The relay no longer answers."));
            press("awayRelayTest");
            compare(last(), {path: "/phones/relay", body: {}});
            store.steps = null;
            press("awayRelayRemove");
            compare(last().path, "/phones/relay/remove");

            // An address that this computer cannot check itself may be kept anyway.
            press("awayOwn");
            tryVerify(() => part("awayAddress").visible);
            verify(!part("awayAnyway").visible);
            part("awayAddress").text = "home.example.org";
            store.steps = [{name: "Reach the address", ok: false, detail: "Nothing answers there."}];
            press("awayAddressKeep");
            compare(last(), {path: "/phones/address", body: {address: "home.example.org"}});
            tryVerify(() => part("awayAnyway").visible);
            store.steps = null;
            press("awayAnyway");
            compare(last(), {path: "/phones/address", body: {address: "home.example.org", anyway: true}});
            store.change({away: {address: "home.example.org", relay: null}});
            tryVerify(() => part("awayAddressNow").visible);
            press("awayAddressRemove");
            compare(last(), {path: "/phones/address", body: {address: ""}});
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
