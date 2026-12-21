// SPDX-License-Identifier: MIT
// MakePicture.qml, the start screen's "Make a picture": not set up, it offers the wizard; set up, the
// description, size and style become one request, the page follows the daemon's background job (writing the
// description, then drawing) and then shows the picture session's pictures, the description used and "Edit and
// redraw" (drawn exactly as written next time); a saved session opened from Conversations shows its pictures;
// a picture chosen to change is shown (or says it cannot be); a picture can be deleted; "Start a new set"
// begins another session; a refusal shows in place. The daemon is a fake `session`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 1400
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: session
        property bool enabled: false
        property var sent: []
        property string state: "idle"
        property string step: "describing"
        property string error: ""
        property var kept: ({})  // session id -> pictures
        function request(method, path, body, ok, fail) {
            sent = sent.concat([{method, path, body}]);
            if (path === "/pictures") ok({enabled: session.enabled});
            else if (method === "POST" && path === "/pictures/make") { session.state = "working"; ok({state: "working", step: "describing", pictures: []}); }
            else if (path === "/pictures/make") {
                if (session.state === "done") {
                    const id = "s1";
                    const pictures = (session.kept[id] || []).concat([{id: "pic" + ((session.kept[id] || []).length + 1) + "000000000000",
                                                                      file: "", prompt: "A fox in deep snow, soft winter light", cost: 0}]);
                    session.kept = Object.assign({}, session.kept, {[id]: pictures});
                    session.state = "idle";
                    ok({state: "done", pictures: pictures.slice(-1), description: "A fox in deep snow, soft winter light", session: id});
                } else ok({state: session.state, step: session.step, error: session.error, description: session.step === "drawing" ? "A fox in deep snow" : "",
                           pictures: []});
            } else if (path.startsWith("/pictures/session?id=")) {
                const id = decodeURIComponent(path.split("=")[1]);
                if (session.kept[id]) ok({id: id, pictures: session.kept[id]}); else fail({error: "Those pictures are no longer kept."});
            } else if (path === "/pictures/delete") {
                const pictures = (session.kept[body.session] || []).filter(item => item.id !== body.id);
                session.kept = Object.assign({}, session.kept, {[body.session]: pictures});
                ok({ok: true});
            }
        }
    }

    HappyBot.MakePicture { id: page; width: parent.width; session: session; pollInterval: 50 }
    SignalSpy { id: setupWanted; target: page; signalName: "setupRequested" }
    SignalSpy { id: started; target: page; signalName: "sessionStarted" }

    TestCase {
        name: "MakePicture"
        when: windowShown

        function test_a_not_set_up_page_offers_the_wizard() {
            session.enabled = false;
            page.load();
            tryVerify(() => findChild(page, "picturesSetUp").visible);
            mouseClick(findChild(page, "picturesSetUp"));
            compare(setupWanted.count, 1);
        }

        function test_words_are_written_out_drawn_and_kept_in_a_session() {
            session.enabled = true;
            page.startAfresh();
            page.load();
            tryVerify(() => page.ready);
            const make = findChild(page, "pictureMake");
            verify(!make.enabled);  // nothing described yet
            findChild(page, "pictureDescription").text = "make me a picture of a fox in snow";
            findChild(page, "pictureSize").currentIndex = 1;
            findChild(page, "pictureStyle").currentIndex = 2;
            mouseClick(make);
            const asked = session.sent.filter(item => item.method === "POST" && item.path === "/pictures/make").pop().body;
            compare([asked.prompt, asked.size, asked.session, asked.as_written],
                    ["make me a picture of a fox in snow, as a colourful illustration", "wide", "", false]);
            compare(make.text, "Writing the description…");
            session.step = "drawing";
            tryCompare(make, "text", "Drawing…", 2000);
            session.state = "done";
            tryVerify(() => findChild(page, "madePictures").visible, 3000);
            compare(page.sessionId, "s1");
            compare(started.signalArguments[started.count - 1][0], "s1");
            verify(findChild(page, "pictureDescriptionUsed").visible);
            // Edit and redraw: the description, drawn exactly as written, into the same session.
            mouseClick(findChild(page, "pictureEditDescription"));
            compare(findChild(page, "pictureDescription").text, "A fox in deep snow, soft winter light");
            verify(findChild(page, "pictureAsWritten").visible && !findChild(page, "pictureStyle").visible);
            mouseClick(make);
            const again = session.sent.filter(item => item.method === "POST" && item.path === "/pictures/make").pop().body;
            compare([again.prompt, again.session, again.as_written], ["A fox in deep snow, soft winter light", "s1", true]);
            session.state = "done";
            tryVerify(() => page.shown.length === 2, 3000);
            // Delete one: asked once, then gone from the session.
            const newest = findChild(findChild(page, "madePictures"), "picture-0");
            findChild(newest, "pictureDelete").clicked();
            findChild(newest, "pictureDeleteYes").clicked();
            tryCompare(page.shown, "length", 1, 2000);
            // Start a new set: a fresh session.
            mouseClick(findChild(page, "pictureNewSet"));
            compare([page.sessionId, page.shown.length], ["", 0]);
        }

        function test_a_saved_session_opens_with_its_pictures() {
            session.enabled = true;
            session.kept = Object.assign({}, session.kept, {old: [{id: "old0000000000000", file: "", prompt: "A lighthouse at dusk"}]});
            page.sessionId = "old";
            tryCompare(page.shown, "length", 1, 2000);
            compare(page.description, "A lighthouse at dusk");
            page.sessionId = "gone";
            tryCompare(page.shown, "length", 0, 2000);
        }

        function test_a_picture_to_change_is_shown() {
            session.enabled = true;
            page.startAfresh();
            page.load();
            const preview = findChild(page, "pictureEditPreview");
            verify(!preview.visible);
            const file = String(Qt.resolvedUrl("../plasmoid/io.github.dragonswithin.happybot/contents/images/happy-bot.svg"))
                .replace(/^file:\/\//, "");
            page.editing = [file];
            tryVerify(() => preview.visible, 2000);
            verify(preview.width > 0 && preview.height > 0);
            compare(findChild(page, "pictureMake").text, "Change it");
            page.editing = ["/no/such/picture.png"];
            tryVerify(() => findChild(page, "pictureEditUnreadable").visible, 2000);
            verify(!preview.visible);
            page.editing = [];
            verify(!preview.visible && !findChild(page, "pictureEditUnreadable").visible);
        }

        function test_a_refusal_shows_in_place() {
            session.enabled = true;
            page.startAfresh();
            session.state = "failed";
            session.error = "Family-safe pictures are on, so this request is not drawn.";
            page.job = {state: "failed", error: session.error, pictures: []};
            verify(findChild(page, "pictureProblem").message.indexOf("Family-safe") === 0);
            session.state = "idle";
            session.error = "";
        }
    }
}
