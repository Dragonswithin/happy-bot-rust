/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The setup wizard's Office apps step (FirstRunSetup.qml): the office suite Happy Bot makes documents,
 * spreadsheets and presentations with and opens them in (src/happy_bot/office_apps.py; `/office` routes in
 * office_routes.py).
 *
 * It lists the suites found on this computer (`GET /office`), each saying which of its apps are there and
 * whether Happy Bot works inside it (the Craft suite) or makes the files itself and opens them there;
 * choosing one saves it (`POST /office`) and the one in use is marked. Below, the suites not installed,
 * the recommended one (the Craft suite) first: "Install" runs the per-user install in a terminal window
 * the user watches (`POST /office/install`, followed every `pollInterval` ms with `GET /office/install`)
 * and chooses the suite once it is there; Nextcloud Office Desktop, which has no per-user package, opens
 * its download page instead. "Don't use an office suite" clears the choice. `configured` and `turnedOff`
 * tell the wizard. `page` is the wizard's DaemonSettings.qml store; its client makes the requests.
 */
ColumnLayout {
    id: office
    required property var page
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    property int pollInterval: 1500
    signal configured()
    signal turnedOff()

    property var info: null  // GET /office
    property string problem: ""
    property bool busy: false
    property var job: ({state: "idle", suite: "", error: ""})
    readonly property bool working: job.state === "working"
    readonly property bool setupBusy: working || busy
    readonly property var suites: info?.suites || []
    readonly property var installed: suites.filter(item => item.installed)
    readonly property var available: suites.filter(item => !item.installed || !item.complete)
        .sort((first, second) => Number(second.recommended) - Number(first.recommended))
    spacing: Kirigami.Units.largeSpacing

    function load() {
        page.client.request("GET", "/office", null, data => {
            office.info = data;
            if (data.install) office.job = data.install;
        }, data => { office.problem = data?.error || Messages.i18n("Could not read the office apps."); });
    }
    function request(method, path, body, done) {
        busy = true;
        problem = "";
        page.client.request(method, path, body, data => { office.busy = false; done(data); },
                            data => { office.busy = false; office.problem = data?.error || Messages.i18n("That did not work."); });
    }
    function choose(id) {
        request("POST", "/office", {suite: id}, data => {
            office.info = data;
            office.page.reload();
            if (id) office.configured(); else office.turnedOff();
        });
    }
    function install(item) {
        if (item.install === "link") {
            Qt.openUrlExternally(item.link);
            return;
        }
        request("POST", "/office/install", {suite: item.id}, data => { office.job = data; });
    }
    function describe(item) {
        const found = item.kinds.map(kind => item.apps[kind]);
        const how = item.controlled ? Messages.i18n("Happy Bot works inside it to make and change files.")
                                    : Messages.i18n("Happy Bot makes the files and opens them here.");
        return item.complete ? Messages.i18n("%1 %2", item.about, how)
                             : Messages.i18n("%1 Only %2 is installed. %3", item.about, found.join(", "), how);
    }
    Component.onCompleted: load()

    Timer {
        interval: office.pollInterval
        repeat: true
        running: office.working
        onTriggered: office.page.client.request("GET", "/office/install", null, data => {
            office.job = data;
            if (data.state === "done") {
                const suite = data.suite;
                office.page.client.request("GET", "/office", null, fresh => {
                    office.info = fresh;
                    if (fresh.suites.some(item => item.id === suite && item.installed)) office.choose(suite);
                }, () => {});
            }
        }, () => {})
    }

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Choose the office suite Happy Bot makes documents, spreadsheets and presentations with.")
    }

    QQC2.Label {
        visible: office.installed.length > 0
        text: Messages.i18n("On this computer")
        font.weight: Font.DemiBold
    }
    Repeater {
        model: office.installed
        delegate: SetupChoice {
            required property var modelData
            objectName: "useOffice-" + modelData.id
            text: modelData.id === office.info?.suite ? Messages.i18n("%1 (in use)", modelData.name) : modelData.name
            hint: office.describe(modelData)
            symbol: modelData.id === office.info?.suite ? "checkmark" : "office-chart-area"
            accent: office.accent
            nativeLook: office.nativeLook
            enabled: !office.setupBusy
            onClicked: office.choose(modelData.id)
        }
    }

    QQC2.Label {
        visible: office.available.length > 0
        text: office.installed.length ? Messages.i18n("Install another") : Messages.i18n("No office suite is installed yet. Install one:")
        font.weight: Font.DemiBold
    }
    Repeater {
        model: office.available
        delegate: SetupChoice {
            required property var modelData
            objectName: "installOffice-" + modelData.id
            text: modelData.install === "link" ? Messages.i18n("Get %1", modelData.name)
                : modelData.installed ? Messages.i18n("Complete %1", modelData.name) : Messages.i18n("Install %1", modelData.name)
            hint: (modelData.recommended ? Messages.i18n("Recommended. ") : "") + modelData.about + " "
                + (modelData.install === "link" ? Messages.i18n("Opens its download page.")
                   : Messages.i18n("Installs for you only, in a terminal window you can watch; no administrator password."))
            symbol: modelData.install === "link" ? "internet-web-browser" : "download"
            accent: office.accent
            nativeLook: office.nativeLook
            enabled: !office.setupBusy
            onClicked: office.install(modelData)
        }
    }

    ColumnLayout {
        visible: office.working
        Layout.fillWidth: true
        ThemedControls.ProgressBar {
            Layout.fillWidth: true
            indeterminate: true
        }
        QQC2.Label {
            objectName: "officeInstallProgress"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("Installing in a terminal window. It finishes there; this page follows it.")
        }
    }

    ThemedControls.Button {
        objectName: "officeTurnOff"
        visible: !!office.info?.suite
        enabled: !office.setupBusy
        text: Messages.i18n("Don't use an office suite")
        icon.name: "edit-delete-remove"
        onClicked: office.choose("")
    }

    ClosableMessage {
        objectName: "officeProblem"
        Layout.fillWidth: true
        message: office.problem || (office.job.state === "failed" ? office.job.error : "")
        type: Kirigami.MessageType.Error
        onDismissed: { office.problem = ""; if (office.job.state === "failed") office.job = {state: "idle", suite: "", error: ""}; }
    }
}
