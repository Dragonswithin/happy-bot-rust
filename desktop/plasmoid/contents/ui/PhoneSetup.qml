/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The switch, pairing and the list of paired phones (ConfigPhones.qml).
 *
 * `info` is the daemon's `GET /phones`, described in docs/PHONE.md. While the page
 * is visible, one long poll (`GET /phones/wait`) follows it, so a phone that asks to
 * pair shows up at once. Pairing shows a picture code and the same code in letters.
 * When a phone has proved the code, both screens show four words, and only "Yes, the
 * same words" here lets it in. Leaving the page closes an open pairing.
 *
 * The ways in from outside the home network are PhoneAway.qml.
 *
 * The daemon never changes a firewall: the page shows the command to run instead.
 * `page` is the DaemonSettings.qml store and only its `client` is used.
 */
ColumnLayout {
    id: phones
    required property var page

    property var info: null  // GET /phones
    property bool busy: false
    property string problem: ""
    property int retryMs: 3000
    property var poll: null
    property string removing: ""
    readonly property var pairing: info?.pairing ?? null
    readonly property string step: pairing?.state ?? ""
    readonly property bool on: info?.state === "on"
    spacing: Kirigami.Units.largeSpacing

    function follow() {
        if (poll || !visible) return;
        const path = info ? "/phones/wait?seen=" + info.revision : "/phones";
        poll = page.client.request("GET", path, null, data => {
            phones.poll = null;
            phones.info = data;
            Qt.callLater(phones.follow);
        }, data => {
            phones.poll = null;
            phones.problem = data?.error || Messages.i18n("Could not read phone access.");
            retry.restart();
        });
    }
    // `done` gets the answer, for what is not part of `info`.
    function send(path, body, done) {
        busy = true;
        problem = "";
        page.client.request("POST", path, body, data => {
            phones.busy = false;
            if (data.phones) phones.info = data;
            if (done) done(data);
        }, data => {
            phones.busy = false;
            phones.problem = data?.error || Messages.i18n("That did not work.");
        });
    }
    function seen(phone) {
        if (phone.connected) return Messages.i18n("Connected now");
        return phone.seen > 0
            ? Messages.i18n("Last here %1", new Date(phone.seen * 1000).toLocaleString(Qt.locale(), Locale.ShortFormat))
            : Messages.i18n("Not used yet");
    }
    onVisibleChanged: if (visible) follow()
    Component.onCompleted: follow()
    Component.onDestruction: {
        if (step === "open" || step === "waiting") page.client.request("POST", "/phones/pair/cancel", {}, null, null);
        if (poll?.abort) poll.abort();
    }
    Timer { id: retry; interval: phones.retryMs; onTriggered: phones.follow() }

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Use this Happy Bot from your Android phone. Only phones that you pair here can connect, and everything between them is encrypted. While this is off, nothing listens on your network.")
    }
    ClosableMessage {
        objectName: "phonesProblem"
        Layout.fillWidth: true
        type: Kirigami.MessageType.Error
        message: phones.problem || (phones.info?.state === "failed" ? phones.info.problem : "")
        onDismissed: phones.problem = ""
    }
    Flow {
        Layout.fillWidth: true
        spacing: Kirigami.Units.largeSpacing
        SetupCheckBox {
            objectName: "phonesEnabled"
            text: Messages.i18n("Let paired phones connect")
            enabled: !!phones.info && !phones.busy
            checked: phones.info?.enabled ?? false
            onToggled: {
                phones.send("/phones", {enabled: checked});
                checked = Qt.binding(() => phones.info?.enabled ?? false);
            }
        }
        ThemedControls.Button {
            objectName: "phonesPause"
            visible: phones.info?.enabled ?? false
            enabled: !phones.busy
            text: phones.info?.state === "paused" ? Messages.i18n("Resume") : Messages.i18n("Pause for an hour")
            icon.name: phones.info?.state === "paused" ? "media-playback-start" : "media-playback-pause"
            onClicked: phones.send("/phones", {pause_minutes: phones.info.state === "paused" ? 0 : 60})
        }
    }

    // --- Pairing -----------------------------------------------------------------------------------
    SetupButton {
        objectName: "phonesPair"
        visible: phones.on && !["open", "waiting", "testing"].includes(phones.step)
        primary: (phones.info?.phones?.length ?? 0) === 0
        text: Messages.i18n("Pair a phone…")
        icon.name: "smartphone"
        enabled: !phones.busy
        onClicked: phones.send("/phones/pair", {})
    }
    QQC2.Label {
        objectName: "phonesOutcome"
        visible: text.length > 0
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: ({
            testing: Messages.i18n("Checking the connection with “%1”…", phones.pairing?.name ?? ""),
            done: Messages.i18n("Paired. You can change what the phone may do below."),
            declined: Messages.i18n("Declined. The phone was not paired."),
            expired: Messages.i18n("The code ran out. Start again for a new one."),
        })[phones.step] ?? ""
    }
    ColumnLayout {
        objectName: "phonesCode"
        visible: phones.step === "open"
        Layout.fillWidth: true
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("Open Happy Bot on your phone and scan this code. It works once, for five minutes.")
        }
        PhoneCode {
            objectName: "phonesPicture"
            rows: phones.pairing?.qr ?? []
            Accessible.name: Messages.i18n("Pairing code as a picture. The same code in letters follows.")
        }
        QQC2.Label { text: Messages.i18n("Or type this code on the phone:") }
        QQC2.Label {
            objectName: "phonesLetters"
            text: phones.pairing?.code ?? ""
            font.family: Kirigami.Theme.fixedWidthFont.family
            font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.8
            Accessible.name: (phones.pairing?.code ?? "").split("").join(" ")
        }
    }
    ColumnLayout {
        objectName: "phonesConfirm"
        visible: phones.step === "waiting"
        Layout.fillWidth: true
        Kirigami.Heading {
            level: 3
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: Messages.i18n("“%1” wants to pair", phones.pairing?.name ?? "")
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("Does the phone show the same four words?")
        }
        QQC2.Label {
            objectName: "phonesWords"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: (phones.pairing?.words ?? []).join("   ")
            font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.5
            font.weight: Font.DemiBold
        }
        Flow {
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing
            SetupButton {
                objectName: "phonesAccept"
                primary: true
                text: Messages.i18n("Yes, the same words")
                icon.name: "dialog-ok"
                enabled: !phones.busy
                onClicked: phones.send("/phones/pair/answer", {accept: true})
            }
            ThemedControls.Button {
                objectName: "phonesDecline"
                text: Messages.i18n("No, refuse this phone")
                icon.name: "dialog-cancel"
                enabled: !phones.busy
                onClicked: phones.send("/phones/pair/answer", {accept: false})
            }
        }
    }
    ThemedControls.Button {
        objectName: "phonesCancel"
        visible: ["open", "testing"].includes(phones.step)
        text: Messages.i18n("Cancel pairing")
        icon.name: "dialog-cancel"
        onClicked: phones.send("/phones/pair/cancel", {})
    }

    // --- Paired phones ------------------------------------------------------------------------------
    Repeater {
        model: phones.info?.phones ?? []
        delegate: ColumnLayout {
            id: row
            required property var modelData
            objectName: "phone-" + modelData.id
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing
            Kirigami.Separator { Layout.fillWidth: true }
            Kirigami.Heading {
                level: 3
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: row.modelData.name
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                opacity: 0.8
                text: [row.modelData.model, phones.seen(row.modelData)].filter(part => part).join(" · ")
            }
            Repeater {
                model: [
                    {key: "chat", text: Messages.i18n("Chat with the assistant and read conversations")},
                    {key: "approve", text: Messages.i18n("Approve changes, and make small ones directly")},
                    {key: "danger", text: Messages.i18n("Approve dangerous actions, each with a fingerprint")},
                    {key: "tools", text: Messages.i18n("Let the assistant use tools on this phone")},
                ]
                delegate: SetupCheckBox {
                    id: allowed
                    required property var modelData
                    readonly property var rights: row.modelData.permissions
                    objectName: "phone-" + modelData.key
                    Layout.fillWidth: true
                    text: modelData.text
                    checked: rights[modelData.key]
                    enabled: !phones.busy && (modelData.key !== "approve" || rights.chat)
                        && (modelData.key !== "danger" || rights.approve)
                    onToggled: {
                        const change = {[modelData.key]: checked};
                        // Each of these permissions rests on the one before it.
                        if (!checked && modelData.key === "chat") change.approve = false;
                        if (!checked && modelData.key !== "tools") change.danger = false;
                        phones.send("/phones/update", {id: row.modelData.id, permissions: change});
                        checked = Qt.binding(() => allowed.rights[allowed.modelData.key]);
                    }
                }
            }
            QQC2.Label {
                objectName: "phoneToolsNote"
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                opacity: 0.8
                text: row.modelData.permissions.tools
                    ? Messages.i18n("Each tool has its own switch in the app on the phone. The app says what was done there.")
                    : Messages.i18n("The assistant does not use the app on this phone. KDE Connect still works where it is set up.")
            }
            PhoneFolders {
                objectName: "phoneSaves"
                Layout.fillWidth: true
                visible: row.modelData.permissions.approve
                enabled: !phones.busy
                title: Messages.i18n("It may save files into these folders and the ones inside them. It never replaces a file.")
                none: Messages.i18n("None yet, so it cannot save files on this computer.")
                folders: row.modelData.write_folders
                onChanged: folders => phones.send("/phones/update", {id: row.modelData.id, write_folders: folders})
            }
            PhoneFolders {
                objectName: "phoneReads"
                Layout.fillWidth: true
                enabled: !phones.busy
                title: Messages.i18n("It may open files in these folders and the ones inside them, on the phone and in a chat. Hidden files stay hidden.")
                none: Messages.i18n("None yet, so it gets only what answers show and what Happy Bot makes for it.")
                folders: row.modelData.read_folders
                onChanged: folders => phones.send("/phones/update", {id: row.modelData.id, read_folders: folders})
            }
            Flow {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing
                ThemedControls.Button {
                    objectName: "phoneRemove"
                    readonly property bool sure: phones.removing === row.modelData.id
                    text: sure ? Messages.i18n("Yes, remove this phone") : Messages.i18n("Remove…")
                    icon.name: "edit-delete-remove"
                    enabled: !phones.busy
                    onClicked: {
                        if (sure) phones.send("/phones/remove", {id: row.modelData.id});
                        phones.removing = sure ? "" : row.modelData.id;
                    }
                }
                ThemedControls.Button {
                    visible: phones.removing === row.modelData.id
                    text: Messages.i18n("Keep it")
                    onClicked: phones.removing = ""
                }
            }
        }
    }

    PhoneAway {
        objectName: "phonesAway"
        visible: phones.info?.enabled ?? false
        Layout.fillWidth: true
        phones: phones
    }

    // --- Reaching this computer ----------------------------------------------------------------------
    ColumnLayout {
        objectName: "phonesNetwork"
        visible: phones.info?.enabled ?? false
        Layout.fillWidth: true
        Kirigami.Separator { Layout.fillWidth: true }
        Kirigami.Heading { level: 3; text: Messages.i18n("Connection") }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("The phone and this computer talk directly while both are in the same network. This computer's addresses: %1", (phones.info?.addresses ?? []).join(", "))
        }
        RowLayout {
            QQC2.Label { text: Messages.i18n("Port:") }
            ThemedControls.SpinBox {
                id: port
                objectName: "phonesPort"
                from: 1024
                to: 65535
                editable: true
                textFromValue: value => String(value)
                valueFromText: text => Number(text) || phones.info.port
                value: phones.info?.port ?? 47800
                Accessible.name: Messages.i18n("Port")
            }
            ThemedControls.Button {
                objectName: "phonesPortSave"
                visible: !!phones.info && port.value !== phones.info.port
                text: Messages.i18n("Use this port")
                enabled: !phones.busy
                onClicked: phones.send("/phones", {port: port.value})
            }
        }
        QQC2.Label {
            visible: !!phones.info?.firewall
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("This computer runs a firewall (%1). To let your phone in, run this once in a terminal:", phones.info?.firewall?.name ?? "")
        }
        RowLayout {
            visible: !!phones.info?.firewall
            Layout.fillWidth: true
            ThemedControls.TextField {
                objectName: "phonesFirewall"
                Layout.fillWidth: true
                readOnly: true
                text: phones.info?.firewall?.command ?? ""
                Accessible.name: Messages.i18n("Firewall command")
            }
            ThemedControls.Button {
                text: Messages.i18n("Copy")
                icon.name: "edit-copy"
                onClicked: phones.page.client.request("POST", "/quick/activate",
                    {action: {type: "copy", target: phones.info.firewall.command}}, null, null)
            }
        }
    }
}
