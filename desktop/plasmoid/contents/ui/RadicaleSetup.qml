/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * Happy Bot's own calendar and contacts server, inside the Calendar & mail step (PimSetup.qml), for a
 * user with no CalDAV/CardDAV server (src/happy_bot/radicale_setup.py, routes in pim_routes.py).
 *
 * With no calendar connected it offers "Set up my own calendar & contacts" (`POST /pim/radicale/setup`),
 * which runs in the daemon's background; while it works this panel asks for `GET /pim` every
 * `pollMs` (through `reloadRequested`, which PimSetup answers) and shows the step. When Happy Bot's
 * server is the one in use it says so and offers "Let my other devices use it…": the user types the
 * password those devices will use and "Share" (`POST /pim/radicale/share`) switches the server to
 * HTTPS on every network address, listing the addresses to enter on the phone; "Keep it to this
 * computer" undoes that; "Remove my calendar server" (`POST /pim/radicale/remove`) stops it, keeping
 * the calendars and contacts. `info` is PimSetup's `GET /pim` answer; `send(path, body)` is its
 * request helper, which updates `info` and reports problems.
 */
ColumnLayout {
    id: panel
    required property var info
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    property bool busy: false
    property int pollMs: 1500
    property bool hidden: false  // PimSetup's own form is open, or this system cannot run a server
    signal send(string path, var body)
    signal reloadRequested()

    readonly property var radicale: info?.radicale || null
    readonly property bool working: radicale?.job?.state === "working"
    readonly property bool offered: !!radicale && !info?.dav?.ready && !radicale.in_use
    property bool sharing: false  // the password form is open
    Layout.fillWidth: true
    visible: !hidden && (working || offered || !!radicale?.in_use || radicale?.job?.state === "failed")

    Timer {
        interval: panel.pollMs
        repeat: true
        running: panel.working
        onTriggered: panel.reloadRequested()
    }

    // --- No server yet -------------------------------------------------------------------------
    QQC2.Label {
        visible: panel.offered && !panel.working
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("No calendar server? Happy Bot can run one on this computer (Radicale). Your calendars and contacts stay here, and only this computer can reach it unless you choose to share it with your phone.")
    }
    SetupButton {
        objectName: "radicaleSetUp"
        visible: panel.offered && !panel.working
        accent: panel.accent
        nativeLook: panel.nativeLook
        text: Messages.i18n("Set up my own calendar & contacts")
        icon.name: "view-calendar-day"
        enabled: !panel.busy
        onClicked: panel.send("/pim/radicale/setup", {})
    }
    RowLayout {
        visible: panel.working
        Layout.fillWidth: true
        ThemedControls.ProgressBar { Layout.fillWidth: true; indeterminate: true }
        QQC2.Label { objectName: "radicaleStep"; text: panel.radicale?.job?.step || Messages.i18n("Setting up…") }
    }

    // --- Happy Bot's server is the one in use ----------------------------------------------------
    QQC2.Label {
        objectName: "radicaleInUse"
        visible: !!panel.radicale?.in_use
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: panel.radicale?.shared
            ? Messages.i18n("This is Happy Bot's own calendar server. Your other devices can sync with it as user %1 and the password you chose, at:", panel.radicale?.user || "")
            : Messages.i18n("This is Happy Bot's own calendar server, on this computer only.")
    }
    Repeater {
        model: panel.radicale?.in_use ? (panel.radicale?.addresses || []) : []
        delegate: QQC2.Label {
            required property string modelData
            objectName: "radicaleAddress"
            Layout.leftMargin: Kirigami.Units.largeSpacing
            text: modelData
            textFormat: Text.PlainText
            font.family: "monospace"
        }
    }
    QQC2.Label {
        visible: !!panel.radicale?.shared
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Use a CalDAV/CardDAV app such as DAVx⁵ and accept this computer's own certificate when it asks. If your devices cannot connect, this computer's firewall may need the port opened.")
    }
    ColumnLayout {
        objectName: "radicaleShareForm"
        visible: panel.sharing && !!panel.radicale?.in_use && !panel.radicale?.shared
        Layout.fillWidth: true
        Kirigami.FormLayout {
            Layout.fillWidth: true
            ThemedControls.PasswordField {
                id: sharePassword
                objectName: "radicalePassword"
                Kirigami.FormData.label: Messages.i18n("Password for your devices:")
                Layout.fillWidth: true
            }
        }
        RowLayout {
            SetupButton {
                objectName: "radicaleShareSave"
                accent: panel.accent
                nativeLook: panel.nativeLook
                primary: true
                text: Messages.i18n("Share")
                icon.name: "network-connect"
                enabled: !panel.busy && sharePassword.text.length >= 8
                onClicked: {
                    panel.send("/pim/radicale/share", {share: true, password: sharePassword.text});
                    sharePassword.text = "";
                    panel.sharing = false;
                }
            }
            ThemedControls.Button {
                text: Messages.i18n("Cancel")
                enabled: !panel.busy
                onClicked: { panel.sharing = false; sharePassword.text = ""; }
            }
        }
    }
    RowLayout {
        visible: !!panel.radicale?.in_use && !panel.sharing
        ThemedControls.Button {
            objectName: "radicaleShare"
            text: panel.radicale?.shared ? Messages.i18n("Keep it to this computer") : Messages.i18n("Let my other devices use it…")
            icon.name: panel.radicale?.shared ? "network-disconnect" : "smartphone"
            enabled: !panel.busy
            onClicked: {
                if (panel.radicale?.shared) panel.send("/pim/radicale/share", {share: false});
                else panel.sharing = true;
            }
        }
        ThemedControls.Button {
            objectName: "radicaleRemove"
            text: Messages.i18n("Remove my calendar server")
            icon.name: "edit-delete-remove"
            enabled: !panel.busy
            onClicked: panel.send("/pim/radicale/remove", {})
        }
    }
    QQC2.Label {
        visible: !!panel.radicale?.in_use && !panel.sharing
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Removing the server keeps your calendars and contacts on this computer; setting it up again brings them back.")
    }
    ClosableMessage {
        objectName: "radicaleFailed"
        Layout.fillWidth: true
        message: panel.radicale?.job?.state === "failed" ? Messages.i18n("Setting up your calendar server failed: %1", panel.radicale.job.error) : ""
        type: Kirigami.MessageType.Error
    }
}
