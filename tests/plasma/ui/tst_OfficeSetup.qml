// SPDX-License-Identifier: MIT
// OfficeSetup.qml, the wizard's Office apps step: an installed suite is listed with what Happy Bot does with it
// and chosen with one press (marked "in use"); with none installed the recommended Craft suite is offered first,
// its install is followed to the end and the suite is then chosen; Nextcloud Office Desktop offers its download
// page; "Don't use an office suite" clears the choice; the choices follow a switch between a mascot look and
// Native while the page is open and still work afterwards. The daemon is a fake `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 1400
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: store
        property var sent: []
        property var installedIds: ["craft"]
        property string suite: ""
        property string jobState: "idle"
        property string jobSuite: ""
        property int reloads: 0
        function suites() {
            const all = [["craft", "Craft suite", "craft", true], ["libreoffice", "LibreOffice", "flathub", false],
                         ["nextcloud", "Nextcloud Office Desktop", "link", false]];
            return all.map(([id, name, install, controlled]) => {
                const on = store.installedIds.includes(id);
                return {id, name, about: name + " about.", install, controlled, link: install === "link" ? "https://nextcloud.com/office/" : "",
                        installed: on, complete: on, recommended: id === "craft",
                        kinds: on ? ["documents", "spreadsheets", "presentations"] : [],
                        apps: {documents: "Docs", spreadsheets: "Sheets", presentations: "Slides"}};
            });
        }
        property var client: ({request: function(method, path, body, ok, fail) {
            store.sent = store.sent.concat([{method, path, body}]);
            if (method === "GET" && path === "/office")
                ok({suite: store.suite, suites: store.suites(), recommended: "craft", install: {state: store.jobState, suite: store.jobSuite, error: ""}});
            else if (method === "POST" && path === "/office") {
                store.suite = body.suite;
                ok({suite: store.suite, suites: store.suites(), recommended: "craft", install: {state: "idle"}});
            } else if (method === "POST" && path === "/office/install") {
                store.jobState = "working";
                store.jobSuite = body.suite;
                ok({state: "working", suite: body.suite, error: ""});
            } else if (method === "GET" && path === "/office/install") ok({state: store.jobState, suite: store.jobSuite, error: ""});
            else fail({error: "not faked"});
        }})
        function reload() { reloads += 1 }
    }

    HappyBot.OfficeSetup { id: step; width: parent.width; page: store; pollInterval: 50; accent: "#e0559b" }
    SignalSpy { id: configured; target: step; signalName: "configured" }
    SignalSpy { id: turnedOff; target: step; signalName: "turnedOff" }

    TestCase {
        name: "OfficeSetup"
        when: windowShown

        function test_an_installed_suite_is_chosen_and_marked() {
            store.installedIds = ["craft"];
            store.suite = "";
            step.load();
            tryVerify(() => findChild(step, "useOffice-craft") !== null);
            const craft = findChild(step, "useOffice-craft");
            verify(craft.hint.indexOf("works inside it") >= 0);
            verify(findChild(step, "installOffice-craft") === null);  // complete: nothing to install
            mouseClick(craft);
            compare(store.sent[store.sent.length - 1].body, {suite: "craft"});
            compare(configured.count, 1);
            tryCompare(findChild(step, "useOffice-craft"), "text", "Craft suite (in use)");
            verify(store.reloads > 0);
            mouseClick(findChild(step, "officeTurnOff"));
            compare(store.suite, "");
            compare(turnedOff.count, 1);
        }

        function test_with_none_installed_the_craft_suite_is_offered_first_installed_and_chosen() {
            store.installedIds = [];
            store.suite = "";
            store.jobState = "idle";
            step.load();
            tryVerify(() => findChild(step, "installOffice-craft") !== null);
            waitForRendering(step);
            compare(step.available[0].id, "craft");
            const install = findChild(step, "installOffice-craft");
            verify(install.hint.indexOf("Recommended.") === 0);
            compare(findChild(step, "installOffice-nextcloud").text, "Get Nextcloud Office Desktop");
            mouseClick(install);
            compare(store.sent[store.sent.length - 1].path, "/office/install");
            verify(findChild(step, "officeInstallProgress").visible);
            store.installedIds = ["craft"];
            store.jobState = "done";
            tryCompare(store, "suite", "craft", 3000);
            store.jobState = "idle";
        }

        function test_the_choices_follow_the_look_and_still_work() {
            store.installedIds = ["craft", "libreoffice"];
            store.suite = "";
            step.load();
            tryVerify(() => findChild(step, "useOffice-libreoffice") !== null);
            waitForRendering(step);
            const choice = findChild(step, "useOffice-libreoffice");
            compare(choice.nativeLook, false);
            compare(String(choice.accent), "#e0559b");
            step.nativeLook = true;
            compare(findChild(step, "useOffice-libreoffice").nativeLook, true);
            waitForRendering(step);
            mouseClick(findChild(step, "useOffice-libreoffice"));
            compare(store.suite, "libreoffice");
            step.nativeLook = false;
            compare(findChild(step, "useOffice-craft").nativeLook, false);
        }
    }
}
