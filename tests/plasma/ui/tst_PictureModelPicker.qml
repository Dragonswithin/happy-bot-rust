// SPDX-License-Identifier: MIT
// PictureModelPicker.qml, Make a picture's model choice: the models offered are listed with what each lacks
// (new pictures only, a download, may be slow); picking another and "Download and use" asks the daemon to
// switch without a test picture, shows the job's progress and reports `switched` when it is done; a failed
// switch says why; a model that cannot change pictures is pointed out while a picture is chosen; a connected
// or online service is only named. The daemon is a fake `session` that keeps each request for the test.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 600
    height: 400
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: session
        property var sent: []
        property var job: ({state: "working", message: "Downloading", completed: 5, total: 10})
        function request(method, path, body, ok, fail) {
            sent = sent.concat([{method, path, body}]);
            if (method === "POST" && path === "/pictures/local") {
                if (body.model === "broken") fail({error: "Local only is on, so nothing can be downloaded. Turn it off first."});
                else ok({state: "working", message: "Preparing", completed: 0, total: 0});
            } else if (path === "/pictures/local") ok(session.job);
        }
    }

    readonly property var localInfo: ({enabled: true, service: "local", model: "turbo",
        local: {model: "turbo", models: [
            {id: "turbo", title: "Turbo", edits: false, downloaded: true, fits: true, download_gb: 0, about: "Fast."},
            {id: "kontext", title: "Kontext", edits: true, downloaded: false, fits: false, download_gb: 12.3, about: "Changes pictures."},
            {id: "broken", title: "Broken", edits: true, downloaded: true, fits: true, download_gb: 0, about: ""}]}})

    HappyBot.PictureModelPicker { id: picker; width: parent.width; session: session; pollInterval: 30 }
    SignalSpy { id: switched; target: picker; signalName: "switched" }

    TestCase {
        name: "PictureModelPicker"
        when: windowShown

        function init() {
            session.sent = [];
            switched.clear();
            picker.info = null;
            picker.chosen = "";
            picker.problem = "";
            picker.job = {state: "idle", message: ""};
            picker.editing = false;
            picker.info = localInfo;
        }

        function test_lists_models_with_what_each_lacks() {
            const box = findChild(picker, "pictureModel");
            verify(box.visible);
            compare(box.model, ["Turbo (new pictures only)", "Kontext (12.3 GB to download, may be slow here)", "Broken"]);
            compare(box.currentIndex, 0);  // the model in use
            verify(!findChild(picker, "pictureUseModel").visible);
        }

        function test_download_and_use_follows_the_job() {
            findChild(picker, "pictureModel").activated(1);
            const use = findChild(picker, "pictureUseModel");
            verify(use.visible);
            compare(use.text, "Download and use");
            compare(findChild(picker, "pictureModelAbout").text, "Changes pictures.");
            use.clicked();
            const asked = session.sent.filter(item => item.method === "POST").pop();
            compare([asked.body.model, asked.body.test], ["kontext", false]);
            verify(picker.working);
            tryVerify(() => findChild(picker, "pictureModelProgress").value === 5);
            session.job = {state: "done", message: "Kontext is ready.", picture: null};
            tryCompare(switched, "count", 1);
            compare(picker.chosen, "");
            session.job = {state: "working", message: "Downloading", completed: 5, total: 10};
        }

        function test_a_refused_switch_says_why() {
            findChild(picker, "pictureModel").activated(2);
            compare(findChild(picker, "pictureUseModel").text, "Use it");
            findChild(picker, "pictureUseModel").clicked();
            verify(findChild(picker, "pictureModelProblem").message.indexOf("Local only") === 0);
            verify(!picker.working);
        }

        function test_a_model_that_cannot_change_pictures_is_pointed_out() {
            verify(!picker.cannotEdit);
            picker.editing = true;
            verify(picker.cannotEdit);
            verify(findChild(picker, "pictureModelCannotEdit").visible);
        }

        function test_another_service_is_only_named() {
            picker.info = {enabled: true, service: "openai", model: "gpt-image-1", local: localInfo.local};
            verify(!findChild(picker, "pictureModel").visible);
            verify(findChild(picker, "pictureService").visible);
            compare(findChild(picker, "pictureService").text, "Pictures are made by gpt-image-1. Change it in the setup wizard.");
        }
    }
}
