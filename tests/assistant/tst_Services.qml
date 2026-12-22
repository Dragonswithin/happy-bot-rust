// Drive the ported setup pages for photos, office, Home Assistant and mail
// against the isolated Rust daemon. smoke.sh supplies the fixtures: failing
// container engines, a fake Flatpak list with ONLYOFFICE, a fake
// LibreOffice, a picture folder with one photo, and no local Immich probe.
// Each test restores the settings it changes.
import QtQuick
import QtCore as QtCore
import QtTest
import "../ui" as Happy

Item {
    width: 720
    height: 1400
    QtObject {
        id: store
        property int reloads: 0
        readonly property var client: Happy.DaemonClient {}
        function reload() { reloads++ }
    }
    Column {
        width: 700
        Happy.PhotoSetup { id: photos; width: 700; page: store }
        Happy.OfficeSetup { id: office; width: 700; page: store }
        Happy.HomeSetup { id: home; width: 700; page: store }
        Happy.PimSetup { id: pim; width: 700; page: store }
    }
    AssistantTestCase {
        name: "ServiceSetup"
        when: windowShown

        function test_photos_folders() {
            tryVerify(() => !!photos.info, 6000)
            compare(photos.info.enabled, false)
            compare(photos.info.found, null)
            compare(photos.info.readiness.compose, false)
            compare(photos.info.index.state, "idle")
            verify(findChild(photos, "photoChoices").visible)
            const home = String(QtCore.StandardPaths.writableLocation(QtCore.StandardPaths.HomeLocation)).replace(/^file:\/\//, "")
            photos.mode = "folders"
            // Its own folder: tst_Pictures.qml saves into ~/Pictures earlier.
            photos.pictures = [home + "/Pictures/Trip"]
            clickWhenSettled(findChild(photos, "useFolders"))
            tryVerify(() => photos.info?.source === "folders" && photos.info?.index?.state === "done", 8000)
            compare(photos.info.index.photos, 1)
            verify(findChild(photos, "photosOn").visible)
            clickWhenSettled(findChild(photos, "turnOffPhotos"))
            tryVerify(() => photos.info.enabled === false, 4000)
        }

        function test_office_choice() {
            tryVerify(() => !!office.info, 6000)
            compare(office.info.suite, "")
            verify(office.installed.some(item => item.id === "libreoffice" && item.complete))
            verify(office.installed.some(item => item.id === "onlyoffice"))
            const use = findChild(office, "useOffice-libreoffice")
            verify(use)
            clickWhenSettled(use)
            tryVerify(() => office.info.suite === "libreoffice", 4000)
            tryVerify(() => findChild(office, "officeTurnOff").visible)
            clickWhenSettled(findChild(office, "officeTurnOff"))
            tryVerify(() => office.info.suite === "", 4000)
            compare(office.problem, "")
        }

        function test_home_refuses_plain_internet() {
            tryVerify(() => !!home.info, 6000)
            compare(home.info.ready, false)
            compare(home.own.set_up, false)
            verify(findChild(home, "homeOwnOffer").visible)
            home.editing = true
            findChild(home, "homeUrl").text = "http://93.184.216.34:8123"
            findChild(home, "homeToken").text = "fixture-token"
            const connect = findChild(home, "homeConnect")
            tryVerify(() => connect.visible && connect.enabled)
            connect.clicked()  // below the window's fold in the portable layout
            tryVerify(() => home.problem.indexOf("plain http") >= 0, 4000)
            compare(home.info.ready, false)
        }

        function test_mail_guess_and_radicale_panel() {
            tryVerify(() => !!pim.info, 6000)
            verify(findChild(pim, "radicalePanel").visible)
            compare(pim.info.radicale.job.state, "idle")
            pim.editingMail = true
            findChild(pim, "mailAddress").text = "me@gmail.com"
            const guess = findChild(pim, "mailGuess")
            tryVerify(() => guess.visible && guess.enabled)
            clickWhenSettled(guess)
            tryCompare(findChild(pim, "imapHost"), "text", "imap.gmail.com", 4000)
            verify(pim.gmail)
            verify(pim.note.length > 0)
        }
    }
}
