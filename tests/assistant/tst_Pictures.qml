// Drive the ported picture controls against the isolated Rust daemon: connect
// the loopback fixture as the user's own generator in PictureSetup.qml (test,
// test picture, use), make a picture in MakePicture.qml through the daemon's
// background job, then save, copy and set it as the wallpaper from the
// PicturesCard.qml it shows. The fixture model in model.py draws a 1x1 PNG;
// wl-copy and the wallpaper programs are recording fakes from smoke.sh.
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 800
    height: 1600
    QtObject {
        id: wizard
        property int reloads: 0
        property string reported: ""
        readonly property var client: Happy.DaemonClient {}
        function reload() { reloads++ }
        function report(text, bad) { reported = text }
    }
    Happy.PictureSetup {
        id: setup
        width: 760
        page: wizard
    }
    Happy.MakePicture {
        id: maker
        y: 900
        width: 760
        session: wizard.client
        pollInterval: 100
    }
    SignalSpy { id: configured; target: setup; signalName: "configured" }
    SignalSpy { id: started; target: maker; signalName: "sessionStarted" }
    Component {
        id: prices
        Happy.PicturesCard {
            width: 360
            client: wizard.client
            pictures: [{cost: null}, {cost: 0}, {cost: 0.125}]
        }
    }
    AssistantTestCase {
        name: "Pictures"
        when: windowShown

        function modelAddress() {
            let base = ""
            wizard.client.request("GET", "/settings", null, data => {
                const models = (data.settings || data).models || {}
                base = String(models.Demo?.base_url || "").replace(/\/v1$/, "")
            }, () => {})
            tryVerify(() => base !== "", 4000)
            return base
        }
        function click(parent, name) {
            const control = findChild(parent, name)
            verify(!!control, name)
            tryVerify(() => control.visible && control.enabled, 4000, name)
            clickWhenSettled(control)
        }

        function test_1_connect_own_generator() {
            tryVerify(() => !!setup.info, 8000)
            verify(!setup.info.enabled)
            verify(setup.info.local.models.length > 0)
            compare(setup.info.services.openai.url, "https://api.openai.com")
            const base = modelAddress()
            click(setup, "pictureOwn")
            compare(setup.mode, "own")
            findChild(setup, "pictureAddress").text = base
            click(setup, "pictureCheck")
            tryVerify(() => setup.tested, 6000)
            compare(setup.testDetail, "1 model(s) offered")
            click(setup, "pictureTestPicture")
            tryVerify(() => setup.sample.length === 1, 6000)
            verify(setup.sample[0].file.endsWith(".png"))
            click(setup, "pictureUse")
            tryCompare(configured, "count", 1, 6000)
            verify(setup.info.enabled)
            compare(setup.info.url, base)
            verify(setup.info.own_server)
            tryVerify(() => findChild(setup, "picturesOn").visible)
            const original = setup.info
            setup.info = Object.assign({}, original, {own_server:false, monthly_cap:10, spent:null})
            const spending = findChild(setup, "pictureSpending")
            tryVerify(() => spending.visible && spending.text.includes("unknown") && spending.text.includes("paused"))
            setup.info = Object.assign({}, setup.info, {spent:0})
            tryVerify(() => spending.text.includes("0.00") && !spending.text.includes("unknown"))
            setup.info = original
            click(setup, "avoidText")
            tryCompare(wizard, "reported", "Saved.", 4000)
            // "Saved." can arrive before the page re-reads the setting.
            tryVerify(() => setup.info.avoid_text === false, 4000)
            click(setup, "pictureRecommended")
            tryVerify(() => setup.info.avoid_text === true, 4000)
            verify(wizard.reloads >= 3)
        }

        function test_2_make_and_use_a_picture() {
            maker.load()
            tryVerify(() => maker.ready, 4000)
            findChild(maker, "pictureDescription").text = "a fox in the snow"
            click(maker, "pictureMake")
            tryVerify(() => maker.working, 4000)
            tryCompare(started, "count", 1, 15000)
            verify(maker.sessionId.length > 0)
            tryVerify(() => maker.shown.length === 1, 4000)
            compare(maker.shown[0].asked, "a fox in the snow")
            verify(maker.description.length > 0, "the private model's description")
            const card = findChild(maker, "madePictures")
            tryVerify(() => card.visible)
            const picture = findChild(card, "picture-0")
            tryVerify(() => findChild(picture, "pictureSave").visible, 6000)
            click(picture, "pictureSave")
            tryVerify(() => picture.note.indexOf("Pictures/Happy Bot/") >= 0, 4000)
            verify(!picture.failed)
            click(picture, "pictureCopy")
            tryCompare(picture, "note", "Copied.", 4000)
            click(picture, "pictureWallpaper")
            tryVerify(() => picture.note.indexOf("Your wallpaper is now this picture") === 0, 4000)
            verify(!picture.failed, picture.note)
        }

        function test_3_turn_picture_making_off() {
            setup.load()
            tryVerify(() => setup.info?.enabled === true, 4000)
            click(setup, "turnOffPictures")
            tryVerify(() => setup.info.enabled === false, 4000)
            maker.load()
            tryVerify(() => !maker.ready, 4000)
        }
        function test_costs_data() {
            return [{tag: "Rivet", nativeLook: false}, {tag: "Native", nativeLook: true}]
        }
        function test_costs(data) {
            const card = createTemporaryObject(prices, maker.parent,
                {nativeLook: data.nativeLook, accent: Happy.Look.robotDesign("rivet").accent})
            verify(!!card)
            function price(index) {
                return findChild(findChild(card, "picture-" + index), "pictureCost")
            }
            verify(price(0).visible)
            verify(price(0).text.includes("unknown"))
            verify(!price(1).visible)
            verify(price(2).visible)
            verify(!price(2).text.includes("unknown"))
        }
    }
}
