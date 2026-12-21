// SPDX-License-Identifier: MIT
// OwnServerForm.qml ("Use my own server"): the address as typed goes to the daemon, which finds the API
// address and the models; a failure says what to check; a found server's model is picked from a list;
// plain http to the internet needs "Connect without encryption anyway" first; and the model is sent as
// the user's own server. The daemon is a fake `client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 640
    height: 700
    function i18n(text) { return text }
    function i18np(single, plural, count) { return count === 1 ? single : plural }

    QtObject {
        id: daemon
        property var asked: []
        property var client: ({request: function(method, path, body, ok, fail) {
            daemon.asked = daemon.asked.concat([body]);
            if (body.address === "nothing:1") fail({error: "Nothing is listening at that address."});
            else ok({base_url: body.address === "8.8.8.8:11434" ? "http://8.8.8.8:11434/v1" : "http://192.168.1.50:11434/v1",
                     models: ["llama3.3:70b", "qwen3:14b"], unencrypted: body.address === "8.8.8.8:11434"});
        }})
    }

    HappyBot.OwnServerForm {
        id: form
        width: parent.width
        client: daemon.client
        accent: "#3daee9"
        nativeLook: false
        busy: false
        manualOrder: false
    }
    SignalSpy { id: submitted; target: form; signalName: "submitted" }

    TestCase {
        name: "OwnServerForm"
        when: windowShown

        function type(text) {
            const field = findChild(form, "ownServerAddress");
            field.text = text;
        }

        function init() {
            submitted.clear();
            form.found = null;
            form.problem = "";
        }

        function test_a_server_that_cannot_be_reached_says_what_to_check() {
            type("nothing:1");
            mouseClick(findChild(form, "findOwnServerModels"));
            compare(form.problem, "Nothing is listening at that address.");
            verify(findChild(form, "ownServerProblem").visible);
            verify(!findChild(form, "ownServerFound").visible);
        }

        function test_a_home_server_is_added_as_the_users_own() {
            type("192.168.1.50:11434");
            mouseClick(findChild(form, "findOwnServerModels"));
            compare(daemon.asked[daemon.asked.length - 1].address, "192.168.1.50:11434");
            verify(findChild(form, "ownServerFound").visible);
            compare(findChild(form, "ownServerModel").count, 2);
            verify(!findChild(form, "allowUnencrypted").visible);
            const add = findChild(form, "addOwnServerModel");
            verify(add.enabled);
            mouseClick(add);
            compare(submitted.count, 1);
            const body = submitted.signalArguments[0][0];
            compare(body.base_url, "http://192.168.1.50:11434/v1");
            compare(body.model, "llama3.3:70b");
            verify(body.own_server);
            compare(submitted.signalArguments[0][1], "none");
        }

        function test_plain_http_to_the_internet_needs_a_yes_first() {
            type("8.8.8.8:11434");
            mouseClick(findChild(form, "findOwnServerModels"));
            const allow = findChild(form, "allowUnencrypted");
            verify(allow.visible);
            const add = findChild(form, "addOwnServerModel");
            verify(!add.enabled);
            mouseClick(allow);
            verify(add.enabled);
            mouseClick(add);
            verify(submitted.signalArguments[0][0].allow_unencrypted);
        }

        function test_changing_the_address_forgets_what_was_found() {
            type("192.168.1.50:11434");
            mouseClick(findChild(form, "findOwnServerModels"));
            verify(!!form.found);
            type("192.168.1.51:11434");
            verify(!form.found);
        }
    }
}
