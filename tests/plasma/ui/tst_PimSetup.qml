// SPDX-License-Identifier: MIT
// PimSetup.qml, the wizard's Calendar & mail step: "Find my calendars" lists the server's calendars and address
// books, all ticked; "Use these" saves the ticked ones with the calendar new events go to; "Find settings" fills
// in the mail servers for an address and "Use this mail account" saves them; a saved password is never sent back
// (left empty, null keeps it); Disconnect forgets an account; the controls follow a switch between a mascot look
// and Native with the form open and still work afterwards. With no calendar connected, "Set up my own
// calendar & contacts" starts Happy Bot's Radicale (RadicaleSetup.qml), the page follows its progress
// until it is done, and sharing it asks for the devices' password, in both looks. The daemon is a fake
// `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 760
    height: 1800
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: store
        property var sent: []
        property var dav: ({url: "", user: "", calendars: [], address_books: [], default_calendar: "", has_password: false, ready: false})
        property var mail: ({address: "", imap_host: "", user: "", has_password: false, ready: false})
        property int reloads: 0
        property var radicale: ({set_up: false, in_use: false, shared: false, user: "", addresses: [],
                                 job: {state: "idle", step: "", error: ""}})
        function view() { return {dav: store.dav, mail: store.mail, radicale: store.radicale}; }
        property var client: ({request: function(method, path, body, ok, fail) {
            store.sent = store.sent.concat([{method, path, body}]);
            if (path === "/pim") ok(store.view());
            else if (path === "/pim/dav/discover")
                ok({calendars: [{url: "https://cloud/cal/personal/", name: "Personal", events: true},
                                {url: "https://cloud/cal/work/", name: "Work", events: true}],
                    address_books: [{url: "https://cloud/book/contacts/", name: "Contacts"}]});
            else if (path === "/pim/dav") {
                store.dav = Object.assign({}, body, {password: undefined, has_password: true, ready: true});
                ok(store.view());
            } else if (path === "/pim/mail/guess")
                ok({imap_host: "imap.example.org", imap_port: 993, imap_security: "ssl", smtp_host: "smtp.example.org",
                    smtp_port: 587, smtp_security: "starttls", user: body.address, found: "published"});
            else if (path === "/pim/mail") {
                store.mail = Object.assign({}, body, {password: undefined, has_password: true, ready: true});
                ok(store.view());
            } else if (path === "/pim/radicale/setup") {
                store.radicale = Object.assign({}, store.radicale, {job: {state: "working", step: "Installing Radicale", error: ""}});
                ok(store.view());
            } else if (path === "/pim/radicale/share") {
                store.radicale = Object.assign({}, store.radicale, {shared: body.share,
                    addresses: body.share ? ["https://192.168.1.20:5555/"] : []});
                ok(store.view());
            } else if (path === "/pim/radicale/remove") {
                store.radicale = Object.assign({}, store.radicale, {set_up: false, in_use: false, shared: false, addresses: []});
                store.dav = {url: "", user: "", calendars: [], address_books: [], has_password: false, ready: false};
                ok(store.view());
            } else if (path === "/pim/dav/remove") {
                store.dav = {url: "", user: "", calendars: [], address_books: [], has_password: false, ready: false};
                ok(store.view());
            } else fail({error: "not faked"});
        }})
        function reload() { reloads += 1 }
    }

    Item {
        id: holder
        width: parent.width
        height: parent.height
        HappyBot.PimSetup { id: step; width: parent.width; page: store; accent: "#e0559b" }
    }
    SignalSpy { id: configured; target: step; signalName: "configured" }
    SignalSpy { id: turnedOff; target: step; signalName: "turnedOff" }

    function last(path) { return store.sent.filter(item => item.path === path).pop().body; }

    TestCase {
        name: "PimSetup"
        when: windowShown

        function test_calendars_are_found_chosen_and_saved() {
            tryVerify(() => step.info !== null);
            waitForRendering(step);
            mouseClick(findChild(step, "davChange"));
            findChild(step, "davUrl").text = "https://cloud.example.org";
            findChild(step, "davUser").text = "ken";
            findChild(step, "davPassword").text = "app-pass";
            waitForRendering(step);
            mouseClick(findChild(step, "davDiscover"));
            tryVerify(() => findChild(step, "collection-Work") !== null);
            waitForRendering(step);
            mouseClick(findChild(step, "collection-Work"));  // untick Work
            findChild(step, "davDefaultCalendar").currentIndex = 0;
            waitForRendering(step);
            mouseClick(findChild(step, "davSave"));
            const saved = last("/pim/dav");
            compare([saved.url, saved.user, saved.password], ["https://cloud.example.org", "ken", "app-pass"]);
            compare(saved.calendars, ["https://cloud/cal/personal/"]);
            compare(saved.address_books, ["https://cloud/book/contacts/"]);
            compare(saved.default_calendar, "https://cloud/cal/personal/");
            compare(configured.count, 1);
            verify(findChild(step, "davConnected").visible);
            // Change again with the password left empty: it goes as null, so the saved one is kept.
            waitForRendering(step);
            mouseClick(findChild(step, "davChange"));
            compare(findChild(step, "davPassword").placeholderText, "Saved");
            waitForRendering(step);
            mouseClick(findChild(step, "davDiscover"));
            compare(last("/pim/dav/discover").password, null);
            waitForRendering(step);
            mouseClick(findChild(step, "davSave"));
            waitForRendering(step);
            mouseClick(findChild(step, "davDisconnect"));
            compare(turnedOff.count, 1);
        }

        function finishRadicale() {
            store.dav = {url: "http://127.0.0.1:5555/", user: "ken", calendars: ["c"], address_books: ["b"],
                         has_password: true, ready: true};
            store.radicale = {set_up: true, in_use: true, shared: false, user: "ken", addresses: [],
                              job: {state: "done", step: "", error: ""}};
        }

        function test_own_server_is_set_up_shared_and_removed_in_both_looks() {
            configured.clear();
            store.dav = {url: "", user: "", calendars: [], address_books: [], has_password: false, ready: false};
            store.radicale = {set_up: false, in_use: false, shared: false, user: "", addresses: [],
                              job: {state: "idle", step: "", error: ""}};
            step.load();
            const panel = findChild(step, "radicalePanel");
            panel.pollMs = 50;
            waitForRendering(step);
            verify(findChild(step, "radicaleSetUp").visible);
            mouseClick(findChild(step, "radicaleSetUp"));
            compare(store.sent[store.sent.length - 1].path, "/pim/radicale/setup");
            tryCompare(findChild(step, "radicaleStep"), "text", "Installing Radicale");
            finishRadicale();  // the daemon finishes; the page's next poll sees it
            tryCompare(configured, "count", 1);
            tryVerify(() => findChild(step, "radicaleInUse").visible);
            verify(!findChild(step, "radicaleSetUp").visible);
            // Share: the form asks for the devices' password; switch looks with it open, then use it.
            waitForRendering(step);
            mouseClick(findChild(step, "radicaleShare"));
            verify(findChild(step, "radicaleShareForm").visible);
            compare(findChild(step, "radicaleShareSave").enabled, false);
            step.nativeLook = true;
            compare(findChild(step, "radicaleShareSave").nativeLook, true);
            findChild(step, "radicalePassword").text = "phone-password";
            waitForRendering(step);
            mouseClick(findChild(step, "radicaleShareSave"));
            const shared = last("/pim/radicale/share");
            compare([shared.share, shared.password], [true, "phone-password"]);
            tryVerify(() => findChild(step, "radicaleAddress") !== null && findChild(step, "radicaleAddress").visible);
            compare(findChild(step, "radicaleAddress").text, "https://192.168.1.20:5555/");
            step.nativeLook = false;
            waitForRendering(step);
            mouseClick(findChild(step, "radicaleShare"));  // now "Keep it to this computer"
            compare(last("/pim/radicale/share").share, false);
            waitForRendering(step);
            mouseClick(findChild(step, "radicaleRemove"));
            compare(store.sent[store.sent.length - 1].path, "/pim/radicale/remove");
            tryVerify(() => findChild(step, "radicaleSetUp").visible);
        }

        function test_mail_settings_are_found_and_saved() {
            waitForRendering(step);
            mouseClick(findChild(step, "mailChange"));
            const access = findChild(step, "readOnlyMail");
            verify(access.checked);
            verify(!findChild(step, "smtpHost").visible);
            step.nativeLook = true;
            compare(access.nativeLook, true);
            mouseClick(access);
            verify(findChild(step, "smtpHost").visible);
            step.nativeLook = false;
            mouseClick(access);
            const address = findChild(step, "mailAddress");
            const google = findChild(step, "googleAppPasswords");
            address.text = "test@GMAIL.com";
            verify(google.visible);
            step.nativeLook = true;
            findChild(step, "imapHost").text = "imap.gmail.com";
            address.text = "test@work.example";
            verify(google.visible);
            findChild(step, "imapHost").text = "";
            verify(!google.visible);
            step.nativeLook = false;
            address.text = "ken@example.org";
            waitForRendering(step);
            mouseClick(findChild(step, "mailGuess"));
            compare(findChild(step, "imapHost").text, "imap.example.org");
            compare([findChild(step, "smtpPort").value, findChild(step, "smtpSecurity").currentIndex], [587, 1]);
            findChild(step, "mailPassword").text = "secret";
            waitForRendering(step);
            mouseClick(findChild(step, "mailSave"));
            const saved = last("/pim/mail");
            compare([saved.imap_host, saved.smtp_security, saved.user, saved.password],
                    ["imap.example.org", "starttls", "ken@example.org", "secret"]);
            compare(saved.read_only, true);
            compare(saved.smtp_host, "");
            verify(findChild(step, "mailConnected").text.includes("read-only"));
            waitForRendering(step);
            mouseClick(findChild(step, "mailChange"));
            verify(access.checked);
            mouseClick(access);
            verify(!findChild(step, "mailSave").enabled);
            findChild(step, "smtpHost").text = "smtp.example.org";
            waitForRendering(step);
            mouseClick(findChild(step, "mailSave"));
            compare(last("/pim/mail").read_only, false);
        }

        function test_the_form_follows_the_look_and_still_works() {
            waitForRendering(step);
            mouseClick(findChild(step, "davChange"));
            const combo = findChild(step, "imapSecurity");
            compare(combo.nativeLook, false);
            step.nativeLook = true;
            compare(findChild(step, "imapSecurity").nativeLook, true);
            findChild(step, "davUrl").text = "https://cloud.example.org";
            findChild(step, "davUser").text = "ken";
            waitForRendering(step);
            mouseClick(findChild(step, "davDiscover"));
            tryVerify(() => findChild(step, "collection-Personal") !== null);
            compare(findChild(step, "davDefaultCalendar").nativeLook, true);
            step.nativeLook = false;
            compare(findChild(step, "davDefaultCalendar").nativeLook, false);
        }
    }
}
