/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The setup wizard's Home Assistant step (FirstRunSetup.qml): connects the user's own Home Assistant
 * (src/happy_bot/home_assistant.py; routes in home_routes.py) so the bar can control its lights,
 * switches, climate, covers and scenes and read its sensors. Locks, alarms and garage doors always ask
 * first (tools/home.py).
 *
 * The user gives Home Assistant's address and a long-lived access token; "Connect" (`POST /home`) checks
 * them against Home Assistant before saving and shows its name. "Also add Home Assistant's own tools"
 * adds its MCP server as an on-demand tool server whose every call asks first. A connected Home
 * Assistant shows where it is, with Change and Disconnect (`POST /home/remove`). The token never comes
 * back from the daemon: a saved one shows as "Saved" and is kept when left empty for the same address.
 *
 * Where Happy Bot can run one (not in SharedUiPreferences `missing`), a user with none is told what Home
 * Assistant is (free, open source, local) and can have Happy Bot set
 * it up on this computer (`POST /home/setup` with the password they will sign in with; it runs in the
 * daemon's background, and this page asks for `GET /home` every `pollMs` meanwhile). Once it is Happy
 * Bot's own, "Open Home Assistant" opens it in the browser to add devices, and "Remove Home Assistant"
 * (`POST /home/own/remove`) stops it, deleting its devices and history only when ticked.
 * `configured` and `turnedOff` tell the wizard; `page` is the wizard's DaemonSettings.qml store.
 */
ColumnLayout {
    id: home
    required property var page
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    signal configured()
    signal turnedOff()

    property var info: null  // GET /home
    property bool editing: false
    property bool busy: false
    property string problem: ""
    property string connectedName: ""
    property int pollMs: 2000
    readonly property var own: info?.own || null
    readonly property bool settingUp: own?.job?.state === "working"
    spacing: Kirigami.Units.largeSpacing

    function load() {
        page.client.request("GET", "/home", null, data => {
            const wasSettingUp = home.settingUp;
            home.info = data;
            if (wasSettingUp && data.own?.job?.state === "done") {  // Happy Bot's own Home Assistant is connected
                home.page.reload();
                home.configured();
            }
        },
                            data => { home.problem = data?.error || Messages.i18n("Could not read the Home Assistant settings."); });
    }
    function send(path, body, done) {
        busy = true;
        problem = "";
        page.client.request("POST", path, body, data => { home.busy = false; home.info = data; done(data); },
                            data => { home.busy = false; home.problem = data?.error || Messages.i18n("That did not work."); });
    }
    function startEditing() {
        homeUrl.text = info?.url || "";
        homeToken.text = "";
        homeMcp.checked = !!info?.mcp;
        editing = true;
    }
    Component.onCompleted: load()
    Timer {
        interval: home.pollMs
        repeat: true
        running: home.settingUp
        onTriggered: home.load()
    }

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Connect your Home Assistant to control lights, switches, heating, blinds and scenes and read its sensors from the bar. Unlocking doors, alarms and garage doors always ask you first.")
    }
    QQC2.Label {
        objectName: "homeConnected"
        visible: !!home.info?.ready && !home.editing
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: home.connectedName
            ? Messages.i18n("Connected to %1 at %2.", home.connectedName, home.info?.url || "")
            : Messages.i18n("Connected to Home Assistant at %1.", home.info?.url || "")
    }
    RowLayout {
        visible: !home.editing
        SetupButton {
            objectName: "homeChange"
            accent: home.accent
            nativeLook: home.nativeLook
            primary: !home.info?.ready
            text: home.info?.ready ? Messages.i18n("Change…") : Messages.i18n("Connect my Home Assistant…")
            icon.name: home.info?.ready ? "configure" : "go-home"
            enabled: !home.busy
            onClicked: home.startEditing()
        }
        ThemedControls.Button {
            objectName: "homeDisconnect"
            visible: !!home.info?.ready
            text: Messages.i18n("Disconnect")
            icon.name: "edit-delete-remove"
            enabled: !home.busy
            onClicked: home.send("/home/remove", {}, data => { home.connectedName = ""; home.page.reload(); home.turnedOff(); })
        }
    }
    // --- No Home Assistant yet: what it is, and setting one up here -------------------------------
    ColumnLayout {
        objectName: "homeOwnOffer"
        visible: !!home.info && !home.info.ready && !home.editing && !SharedUiPreferences.missing.includes("own_home")
        Layout.fillWidth: true
        Kirigami.Heading { level: 3; text: Messages.i18n("Don't have one?") }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("Home Assistant is the most popular free, open-source home automation software. It runs on your own computer with no account or subscription, and works with thousands of devices: smart plugs, bulbs, thermostats, sensors, and brands such as Philips Hue, IKEA, Shelly and TP-Link. You need some of those devices for it to control.")
        }
        QQC2.Label {
            visible: !home.settingUp
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("Happy Bot can set it up on this computer (about 2 GB, with Podman or Docker). Choose the password you will sign in with to add your devices:")
        }
        RowLayout {
            visible: !home.settingUp
            Layout.fillWidth: true
            ThemedControls.PasswordField {
                id: ownPassword
                objectName: "homeOwnPassword"
                Layout.fillWidth: true
                placeholderText: Messages.i18n("At least 8 characters")
            }
            SetupButton {
                objectName: "homeOwnSetUp"
                accent: home.accent
                nativeLook: home.nativeLook
                text: Messages.i18n("Set up Home Assistant")
                icon.name: "go-home"
                enabled: !home.busy && ownPassword.text.length >= 8
                onClicked: home.send("/home/setup", {password: ownPassword.text}, data => { ownPassword.text = ""; })
            }
        }
        RowLayout {
            visible: home.settingUp
            Layout.fillWidth: true
            ThemedControls.ProgressBar { Layout.fillWidth: true; indeterminate: true }
            QQC2.Label { objectName: "homeOwnStep"; text: home.own?.job?.step || Messages.i18n("Setting up…") }
        }
    }

    // --- Happy Bot's own Home Assistant ------------------------------------------------------------
    ColumnLayout {
        objectName: "homeOwn"
        visible: !!home.own?.in_use && !home.editing
        Layout.fillWidth: true
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("This Home Assistant runs on this computer. Open it and sign in as %1 with the password you chose to add your devices; Happy Bot sees them as soon as they are added.", home.own?.user || "")
        }
        RowLayout {
            ThemedControls.Button {
                objectName: "homeOwnOpen"
                text: Messages.i18n("Open Home Assistant")
                icon.name: "internet-web-browser"
                onClicked: Qt.openUrlExternally(home.own.url)
            }
            ThemedControls.Button {
                objectName: "homeOwnRemove"
                text: Messages.i18n("Remove Home Assistant")
                icon.name: "edit-delete-remove"
                enabled: !home.busy
                onClicked: home.send("/home/own/remove", {delete_data: homeDeleteData.checked}, data => {
                    home.connectedName = "";
                    home.page.reload();
                    home.turnedOff();
                })
            }
        }
        SetupCheckBox {
            id: homeDeleteData
            objectName: "homeDeleteData"
            text: Messages.i18n("When removing, also delete its devices, automations and history")
        }
    }

    ColumnLayout {
        objectName: "homeForm"
        visible: home.editing
        Layout.fillWidth: true
        Kirigami.FormLayout {
            Layout.fillWidth: true
            ThemedControls.TextField {
                id: homeUrl
                objectName: "homeUrl"
                Kirigami.FormData.label: Messages.i18n("Address:")
                Layout.fillWidth: true
                placeholderText: "http://homeassistant.local:8123"
            }
            ThemedControls.PasswordField {
                id: homeToken
                objectName: "homeToken"
                Kirigami.FormData.label: Messages.i18n("Access token:")
                Layout.fillWidth: true
                placeholderText: home.info?.has_token && homeUrl.text.replace(/\/+$/, "") === home.info?.url ? Messages.i18n("Saved") : ""
            }
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("In Home Assistant, open your profile, then Security, and under Long-lived access tokens choose Create token.")
        }
        SetupCheckBox {
            id: homeMcp
            objectName: "homeMcp"
            text: Messages.i18n("Also add Home Assistant's own tools (each use asks you first)")
        }
        QQC2.Label {
            visible: homeMcp.checked
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("This needs the Model Context Protocol Server integration added in Home Assistant.")
        }
        RowLayout {
            SetupButton {
                objectName: "homeConnect"
                accent: home.accent
                nativeLook: home.nativeLook
                primary: true
                text: Messages.i18n("Connect")
                icon.name: "network-connect"
                enabled: !home.busy && homeUrl.text.trim().length > 0
                onClicked: home.send("/home", {url: homeUrl.text.trim(), token: homeToken.text || null, mcp: homeMcp.checked}, data => {
                    home.connectedName = data.name || "";
                    home.editing = false;
                    home.page.reload();
                    home.configured();
                })
            }
            ThemedControls.Button {
                text: Messages.i18n("Cancel")
                enabled: !home.busy
                onClicked: home.editing = false
            }
        }
    }
    ThemedControls.ProgressBar {
        visible: home.busy
        Layout.fillWidth: true
        indeterminate: true
    }
    ClosableMessage {
        objectName: "homeProblem"
        Layout.fillWidth: true
        message: home.problem
        type: Kirigami.MessageType.Error
        onDismissed: home.problem = ""
    }
}
