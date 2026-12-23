/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * How phones reach this computer away from home (PhoneSetup.qml): an address of the person's own,
 * or their relay.
 *
 * `phones` is the PhoneSetup page, for `info.away`, `busy` and `send`. The daemon tests either way
 * step by step before it keeps it, and `test` holds the steps of the last test. A setup code is a
 * secret: it is cleared from the field once it is kept, and the daemon never sends it back.
 */
ColumnLayout {
    id: away
    required property var phones

    property string way: ""      // the form that is open: "address", "relay" or none
    property var test: null      // {ok, steps: [{name, ok, detail}]}
    property string tested: ""   // which of the two `test` belongs to
    readonly property string address: phones.info?.away?.address ?? ""
    readonly property var relay: phones.info?.away?.relay ?? null
    spacing: Kirigami.Units.smallSpacing

    function run(kind, path, body) {
        test = null;
        tested = kind;
        phones.send(path, body, data => {
            away.test = data.test ?? null;
            if (!away.test?.ok) return;
            away.way = "";
            code.text = "";
        });
    }
    function forget(path, body) {
        test = null;
        phones.send(path, body);
    }

    Kirigami.Separator { Layout.fillWidth: true }
    Kirigami.Heading { level: 3; text: Messages.i18n("Away from home") }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("At home, the phone finds this computer by itself. For everywhere else, choose one of these ways. Paired phones learn about it when they next connect, and everything stays encrypted between the phone and this computer.")
    }

    // --- What is set up -------------------------------------------------------------------------------
    RowLayout {
        visible: away.address.length > 0
        Layout.fillWidth: true
        QQC2.Label {
            objectName: "awayAddressNow"
            Layout.fillWidth: true
            wrapMode: Text.WrapAnywhere
            textFormat: Text.PlainText
            text: Messages.i18n("Your own address: %1", away.address)
        }
        ThemedControls.Button {
            objectName: "awayAddressRemove"
            text: Messages.i18n("Remove")
            Accessible.name: Messages.i18n("Remove your own address")
            enabled: !away.phones.busy
            onClicked: away.forget("/phones/address", {address: ""})
        }
    }
    RowLayout {
        visible: !!away.relay
        Layout.fillWidth: true
        QQC2.Label {
            objectName: "awayRelayNow"
            Layout.fillWidth: true
            wrapMode: Text.WrapAnywhere
            textFormat: Text.PlainText
            text: Messages.i18n("Your relay: %1", (away.relay?.address ?? "").replace("https://", "")) + "\n"
                + (({connected: Messages.i18n("Connected"), connecting: Messages.i18n("Connecting…"),
                     off: Messages.i18n("Waits until phone access is on"), failed: away.relay?.problem ?? ""})[away.relay?.state] ?? "")
        }
        ThemedControls.Button {
            objectName: "awayRelayTest"
            text: Messages.i18n("Test")
            Accessible.name: Messages.i18n("Test your relay")
            enabled: !away.phones.busy
            onClicked: away.run("relay", "/phones/relay", {})
        }
        ThemedControls.Button {
            objectName: "awayRelayRemove"
            text: Messages.i18n("Remove")
            Accessible.name: Messages.i18n("Remove your relay")
            enabled: !away.phones.busy
            onClicked: away.forget("/phones/relay/remove", {})
        }
    }

    // --- The two ways ---------------------------------------------------------------------------------
    Flow {
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        ThemedControls.Button {
            objectName: "awayOwn"
            text: Messages.i18n("I have my own VPN or address")
            icon.name: "network-vpn"
            checkable: true
            checked: away.way === "address"
            onClicked: { away.test = null; away.way = away.way === "address" ? "" : "address"; }
        }
        ThemedControls.Button {
            objectName: "awayRelay"
            text: Messages.i18n("Set up my own relay")
            icon.name: "network-server"
            checkable: true
            checked: away.way === "relay"
            onClicked: { away.test = null; away.way = away.way === "relay" ? "" : "relay"; }
        }
    }
    ColumnLayout {
        visible: away.way === "address"
        Layout.fillWidth: true
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("The address of this computer in your VPN, or the one that your router passes on to it. Examples: 100.64.0.5 or home.example.org. Add the port after a colon if it is not %1.", String(away.phones.info?.port ?? 47800))
        }
        RowLayout {
            Layout.fillWidth: true
            ThemedControls.TextField {
                id: own
                objectName: "awayAddress"
                Layout.fillWidth: true
                Accessible.name: Messages.i18n("Address of this computer from outside")
                onAccepted: if (keepOwn.enabled) keepOwn.clicked()
            }
            SetupButton {
                id: keepOwn
                objectName: "awayAddressKeep"
                primary: true
                text: Messages.i18n("Test and keep")
                enabled: !away.phones.busy && own.text.trim().length > 0
                onClicked: away.run("address", "/phones/address", {address: own.text})
            }
        }
    }
    ColumnLayout {
        visible: away.way === "relay"
        Layout.fillWidth: true
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("A relay is a small program on a server of yours, or in a free Cloudflare account. It passes the encrypted data on and cannot read it. The guide in the phone app's project, in the folder “relay”, shows how to set one up. It ends with one long line, the setup code. Paste that here. Nobody else should see it.")
        }
        RowLayout {
            Layout.fillWidth: true
            ThemedControls.TextField {
                id: code
                objectName: "awayCode"
                Layout.fillWidth: true
                placeholderText: "https://…/#v=1&k=…"
                Accessible.name: Messages.i18n("Setup code of your relay")
                onAccepted: if (keepRelay.enabled) keepRelay.clicked()
            }
            SetupButton {
                id: keepRelay
                objectName: "awayRelayKeep"
                primary: true
                text: Messages.i18n("Test and keep")
                enabled: !away.phones.busy && code.text.trim().length > 0
                onClicked: away.run("relay", "/phones/relay", {code: code.text})
            }
        }
    }

    // --- The test -------------------------------------------------------------------------------------
    QQC2.Label {
        objectName: "awayTesting"
        visible: away.phones.busy && away.tested !== "" && !away.test
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Testing. This can take up to a minute…")
    }
    Repeater {
        model: away.test?.steps ?? []
        RowLayout {
            id: step
            required property var modelData
            objectName: "awayStep"
            Layout.fillWidth: true
            Accessible.role: Accessible.StaticText
            Accessible.name: (modelData.ok ? Messages.i18n("Worked:") : Messages.i18n("Did not work:")) + " " + modelData.name + ". " + modelData.detail
            Kirigami.Icon {
                Layout.alignment: Qt.AlignTop
                implicitWidth: Kirigami.Units.iconSizes.small
                implicitHeight: implicitWidth
                source: step.modelData.ok ? "dialog-ok" : "dialog-error"
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: step.modelData.name + ": " + step.modelData.detail
            }
        }
    }
    QQC2.Label {
        objectName: "awayOutcome"
        visible: !!away.test
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: away.test?.ok ? Messages.i18n("Everything worked.") : Messages.i18n("Not every step worked, so nothing was changed.")
    }
    ThemedControls.Button {
        objectName: "awayAnyway"
        visible: away.tested === "address" && away.way === "address" && away.test?.ok === false
        text: Messages.i18n("Keep the address anyway")
        enabled: !away.phones.busy
        onClicked: {
            away.forget("/phones/address", {address: own.text, anyway: true});
            away.way = "";
        }
    }
}
