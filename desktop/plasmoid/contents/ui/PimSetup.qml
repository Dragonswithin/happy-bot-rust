/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The setup wizard's Calendar & mail step (FirstRunSetup.qml): the user's own calendar, contacts and mail
 * servers (src/happy_bot/pim_accounts.py; `/pim` routes in pim_routes.py). Self-hosted, open standards
 * only: CalDAV and CardDAV (Nextcloud, Radicale, Baïkal, SOGo) and IMAP/SMTP.
 *
 * Calendar and contacts: the server's address, the user name and an app password; "Find my calendars"
 * (`POST /pim/dav/discover`) lists the calendars and address books on the server, all ticked, with the
 * calendar new events go to; "Use these" saves them (`POST /pim/dav`). Mail: the email address, then
 * "Find settings" (`POST /pim/mail/guess`) fills in the incoming (IMAP) and outgoing (SMTP) servers, which
 * the user can change; "Test" logs in to both (`POST /pim/mail/check`) and "Use this mail account" saves
 * it (`POST /pim/mail`). A connected account shows where it connects, with Change and Disconnect.
 * A user with no calendar server can have Happy Bot run one (RadicaleSetup.qml), and share it with
 * their other devices.
 * Passwords never come back from the daemon: a saved one shows as "Saved" and is kept when left empty.
 * `configured` and `turnedOff` tell the wizard; `page` is the wizard's DaemonSettings.qml store.
 */
ColumnLayout {
    id: pim
    required property var page
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    signal configured()
    signal turnedOff()

    property var info: null  // GET /pim
    property var found: null  // POST /pim/dav/discover
    property var chosen: ({})  // collection url -> ticked
    property bool editingDav: false
    property bool editingMail: false
    readonly property bool gmail: /^(imap\.(gmail|googlemail)\.com\.?)$/i.test(imapHost.text.trim())
        || (!imapHost.text.trim() && /@(gmail|googlemail)\.com$/i.test(mailAddress.text.trim()))
    property string problem: ""
    property string note: ""
    property bool busy: false
    readonly property bool setupBusy: busy
    readonly property var securities: ["ssl", "starttls"]
    spacing: Kirigami.Units.largeSpacing

    function load() {
        page.client.request("GET", "/pim", null, data => {
            const wasWorking = pim.info?.radicale?.job?.state === "working";
            pim.info = data;
            if (wasWorking && data.radicale?.job?.state === "done") {  // Happy Bot's own server is ready
                pim.page.reload();
                pim.configured();
            }
        }, data => { pim.problem = data?.error || Messages.i18n("Could not read the accounts."); });
    }
    function request(path, body, done) {
        busy = true;
        problem = "";
        note = "";
        page.client.request("POST", path, body, data => { pim.busy = false; done(data); },
                            data => { pim.busy = false; pim.problem = data?.error || Messages.i18n("That did not work."); });
    }
    function davBody() {
        return {url: davUrl.text.trim(), user: davUser.text.trim(), password: davPassword.text || null};
    }
    function discover() {
        request("/pim/dav/discover", davBody(), data => {
            pim.found = data;
            const ticked = {};
            for (const item of data.calendars.concat(data.address_books)) ticked[item.url] = true;
            pim.chosen = ticked;
            defaultCalendar.currentIndex = 0;
        });
    }
    function saveDav() {
        const calendars = found.calendars.filter(item => chosen[item.url]).map(item => item.url);
        const books = found.address_books.filter(item => chosen[item.url]).map(item => item.url);
        const usable = found.calendars.filter(item => chosen[item.url] && item.events);
        request("/pim/dav", Object.assign(davBody(), {calendars, address_books: books,
                default_calendar: usable.length ? usable[Math.max(0, defaultCalendar.currentIndex)].url : ""}), data => {
            pim.info = data;
            pim.found = null;
            pim.editingDav = false;
            pim.page.reload();
            pim.configured();
        });
    }
    function mailBody() {
        return {read_only: readOnlyMail.checked, address: mailAddress.text.trim(), imap_host: imapHost.text.trim(), imap_port: imapPort.value,
                imap_security: securities[imapSecurity.currentIndex], smtp_host: readOnlyMail.checked ? "" : smtpHost.text.trim(),
                smtp_port: smtpPort.value, smtp_security: securities[smtpSecurity.currentIndex],
                user: mailUser.text.trim(), password: mailPassword.text || null};
    }
    function fillMail(data) {
        imapHost.text = data.imap_host || "";
        imapPort.value = data.imap_port || 993;
        imapSecurity.currentIndex = Math.max(0, securities.indexOf(data.imap_security));
        smtpHost.text = data.smtp_host || "";
        smtpPort.value = data.smtp_port || 465;
        smtpSecurity.currentIndex = Math.max(0, securities.indexOf(data.smtp_security));
        if (data.user) mailUser.text = data.user;
    }
    function startDav() {
        davUrl.text = info?.dav?.url || "";
        davUser.text = info?.dav?.user || "";
        davPassword.text = "";
        found = null;
        editingDav = true;
    }
    function startMail() {
        readOnlyMail.checked = info?.mail?.ready ? !!info.mail.read_only : true;
        mailAddress.text = info?.mail?.address || "";
        fillMail(info?.mail || {});
        mailUser.text = info?.mail?.user || "";
        mailPassword.text = "";
        editingMail = true;
    }
    function disconnect(name) {
        request(`/pim/${name}/remove`, {}, data => {
            pim.info = data;
            pim.page.reload();
            if (!data.dav.ready && !data.mail.ready) pim.turnedOff();
        });
    }
    Component.onCompleted: load()

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Connect your own calendar, contacts and mail servers, such as Nextcloud, Radicale or your mail server. Happy Bot reads your agenda, finds people, and reads and drafts mail; it sends mail only after you approve the exact message.")
    }

    // --- Calendar and contacts ------------------------------------------------------------
    Kirigami.Heading { level: 3; text: Messages.i18n("Calendar and contacts") }
    QQC2.Label {
        objectName: "davConnected"
        visible: !!pim.info?.dav?.ready && !pim.editingDav
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Connected to %1 as %2: %3 calendars, %4 address books.", pim.info?.dav?.url || "", pim.info?.dav?.user || "",
                   (pim.info?.dav?.calendars || []).length, (pim.info?.dav?.address_books || []).length)
    }
    RowLayout {
        visible: !pim.editingDav
        ThemedControls.Button {
            objectName: "davChange"
            text: pim.info?.dav?.ready ? Messages.i18n("Change…") : Messages.i18n("Connect my calendar…")
            icon.name: pim.info?.dav?.ready ? "configure" : "view-calendar"
            enabled: !pim.busy
            onClicked: pim.startDav()
        }
        ThemedControls.Button {
            objectName: "davDisconnect"
            visible: !!pim.info?.dav?.ready
            text: Messages.i18n("Disconnect")
            icon.name: "edit-delete-remove"
            enabled: !pim.busy
            onClicked: pim.disconnect("dav")
        }
    }
    RadicaleSetup {
        objectName: "radicalePanel"
        info: pim.info
        hidden: pim.editingDav || SharedUiPreferences.missing.includes("own_calendar")
        nativeLook: pim.nativeLook
        accent: pim.accent
        busy: pim.busy
        onReloadRequested: pim.load()
        onSend: (path, body) => pim.request(path, body, data => {
            pim.info = data;
            pim.page.reload();
            if (path === "/pim/radicale/remove" && !data.dav.ready && !data.mail.ready) pim.turnedOff();
        })
    }
    ColumnLayout {
        objectName: "davForm"
        visible: pim.editingDav
        Layout.fillWidth: true
        Kirigami.FormLayout {
            Layout.fillWidth: true
            ThemedControls.TextField {
                id: davUrl
                objectName: "davUrl"
                Kirigami.FormData.label: Messages.i18n("Server address:")
                Layout.fillWidth: true
                placeholderText: "https://cloud.example.org"
            }
            ThemedControls.TextField {
                id: davUser
                objectName: "davUser"
                Kirigami.FormData.label: Messages.i18n("User name:")
                Layout.fillWidth: true
            }
            ThemedControls.PasswordField {
                id: davPassword
                objectName: "davPassword"
                Kirigami.FormData.label: Messages.i18n("App password:")
                Layout.fillWidth: true
                placeholderText: pim.info?.dav?.has_password && davUrl.text === pim.info?.dav?.url ? Messages.i18n("Saved") : ""
            }
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("Use an app password, not your login password. In Nextcloud: Personal settings → Security → Devices & sessions → Create new app password.")
        }
        ThemedControls.Button {
            objectName: "davDiscover"
            text: Messages.i18n("Find my calendars")
            icon.name: "edit-find"
            enabled: !pim.busy && davUrl.text.trim().length > 0 && davUser.text.trim().length > 0
            onClicked: pim.discover()
        }
        Repeater {
            model: pim.found ? pim.found.calendars.concat(pim.found.address_books) : []
            delegate: SetupCheckBox {
                required property var modelData
                objectName: "collection-" + modelData.name
                text: modelData.events === undefined ? Messages.i18n("Contacts: %1", modelData.name) : Messages.i18n("Calendar: %1", modelData.name)
                checked: !!pim.chosen[modelData.url]
                onToggled: pim.chosen = Object.assign({}, pim.chosen, {[modelData.url]: checked})
            }
        }
        RowLayout {
            visible: !!pim.found
            QQC2.Label { text: Messages.i18n("New events go to:") }
            AssistantComboBox {
                id: defaultCalendar
                objectName: "davDefaultCalendar"
                nativeLook: pim.nativeLook
                accent: pim.accent
                model: (pim.found?.calendars || []).filter(item => item.events && pim.chosen[item.url]).map(item => item.name)
            }
        }
        RowLayout {
            SetupButton {
                objectName: "davSave"
                visible: !!pim.found
                accent: pim.accent
                nativeLook: pim.nativeLook
                primary: true
                text: Messages.i18n("Use these")
                icon.name: "dialog-ok"
                enabled: !pim.busy && Object.values(pim.chosen).some(Boolean)
                onClicked: pim.saveDav()
            }
            ThemedControls.Button {
                text: Messages.i18n("Cancel")
                enabled: !pim.busy
                onClicked: { pim.editingDav = false; pim.found = null; }
            }
        }
    }

    // --- Mail -------------------------------------------------------------------------------
    Kirigami.Heading { level: 3; text: Messages.i18n("Mail") }
    QQC2.Label {
        objectName: "mailConnected"
        visible: !!pim.info?.mail?.ready && !pim.editingMail
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: pim.info?.mail?.read_only ? Messages.i18n("Connected (read-only): %1", pim.info.mail.address || pim.info.mail.user)
                                      : Messages.i18n("Connected: %1 (%2).", pim.info?.mail?.address || pim.info?.mail?.user || "", pim.info?.mail?.imap_host || "")
    }
    RowLayout {
        visible: !pim.editingMail
        ThemedControls.Button {
            objectName: "mailChange"
            text: pim.info?.mail?.ready ? Messages.i18n("Change…") : Messages.i18n("Connect my mail…")
            icon.name: pim.info?.mail?.ready ? "configure" : "mail-message"
            enabled: !pim.busy
            onClicked: pim.startMail()
        }
        ThemedControls.Button {
            objectName: "mailDisconnect"
            visible: !!pim.info?.mail?.ready
            text: Messages.i18n("Disconnect")
            icon.name: "edit-delete-remove"
            enabled: !pim.busy
            onClicked: pim.disconnect("mail")
        }
    }
    ColumnLayout {
        objectName: "mailForm"
        visible: pim.editingMail
        Layout.fillWidth: true
        SetupCheckBox {
            id: readOnlyMail
            objectName: "readOnlyMail"
            accent: pim.accent
            nativeLook: pim.nativeLook
            text: Messages.i18n("Read-only access")
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: readOnlyMail.checked ? Messages.i18n("Happy Bot can search and read your inbox.")
                                       : Messages.i18n("Happy Bot can also save drafts and send messages you approve.")
        }
        RowLayout {
            Layout.fillWidth: true
            ThemedControls.TextField {
                id: mailAddress
                objectName: "mailAddress"
                Layout.fillWidth: true
                placeholderText: Messages.i18n("you@example.org")
            }
            ThemedControls.Button {
                objectName: "mailGuess"
                text: Messages.i18n("Find settings")
                enabled: !pim.busy && mailAddress.text.indexOf("@") > 0
                onClicked: pim.request("/pim/mail/guess", {address: mailAddress.text.trim()}, data => {
                    pim.fillMail(data);
                    pim.note = data.found === "gmail" ? Messages.i18n("Gmail server settings filled in.")
                              : data.found === "published" ? Messages.i18n("Your mail domain published these settings.")
                                                          : Messages.i18n("These are the usual names; check them with your mail provider.");
                })
            }
        }
        ColumnLayout {
            visible: pim.gmail
            Layout.fillWidth: true
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("Gmail requires a Google app password for this connection. Turn on 2-Step Verification in your Google Account, create an app password named Happy Bot, and paste the 16-character code below.")
            }
            ThemedControls.Button {
                objectName: "googleAppPasswords"
                text: Messages.i18n("Open Google App Passwords")
                icon.name: "internet-web-browser"
                onClicked: Qt.openUrlExternally("https://myaccount.google.com/apppasswords")
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("If App Passwords is unavailable, your account’s security settings or organization may require Sign in with Google. Happy Bot currently supports app passwords only for Gmail.")
            }
        }
        Kirigami.FormLayout {
            Layout.fillWidth: true
            ThemedControls.TextField { id: imapHost; objectName: "imapHost"; Kirigami.FormData.label: Messages.i18n("Incoming (IMAP):"); Layout.fillWidth: true }
            RowLayout {
                Kirigami.FormData.label: Messages.i18n("Port and security:")
                ThemedControls.SpinBox {
                    wheelEnabled: false
                    id: imapPort
                    objectName: "imapPort"
                    from: 1; to: 65535; value: 993
                }
                AssistantComboBox { id: imapSecurity; objectName: "imapSecurity"; nativeLook: pim.nativeLook; accent: pim.accent; model: ["SSL/TLS", "STARTTLS"] }
            }
            ThemedControls.TextField { id: smtpHost; visible: !readOnlyMail.checked; objectName: "smtpHost"; Kirigami.FormData.label: Messages.i18n("Outgoing (SMTP):"); Layout.fillWidth: true }
            RowLayout {
                visible: !readOnlyMail.checked
                Kirigami.FormData.label: Messages.i18n("Port and security:")
                ThemedControls.SpinBox {
                    wheelEnabled: false
                    id: smtpPort
                    objectName: "smtpPort"
                    from: 1; to: 65535; value: 465
                }
                AssistantComboBox { id: smtpSecurity; objectName: "smtpSecurity"; nativeLook: pim.nativeLook; accent: pim.accent; model: ["SSL/TLS", "STARTTLS"] }
            }
            ThemedControls.TextField { id: mailUser; objectName: "mailUser"; Kirigami.FormData.label: Messages.i18n("User name:"); Layout.fillWidth: true }
            ThemedControls.PasswordField {
                id: mailPassword
                objectName: "mailPassword"
                Kirigami.FormData.label: pim.gmail ? Messages.i18n("Google app password:") : Messages.i18n("Password:")
                Layout.fillWidth: true
                placeholderText: pim.info?.mail?.has_password && imapHost.text === pim.info?.mail?.imap_host ? Messages.i18n("Saved") : ""
            }
        }
        RowLayout {
            ThemedControls.Button {
                objectName: "mailCheck"
                text: Messages.i18n("Test")
                icon.name: "network-connect"
                enabled: !pim.busy && imapHost.text.trim().length > 0
                onClicked: pim.request("/pim/mail/check", pim.mailBody(), data => { pim.note = data.message; })
            }
            SetupButton {
                objectName: "mailSave"
                accent: pim.accent
                nativeLook: pim.nativeLook
                primary: true
                text: Messages.i18n("Use this mail account")
                icon.name: "dialog-ok"
                enabled: !pim.busy && imapHost.text.trim().length > 0 && (readOnlyMail.checked || smtpHost.text.trim().length > 0)
                onClicked: pim.request("/pim/mail", pim.mailBody(), data => {
                    pim.info = data;
                    pim.editingMail = false;
                    pim.page.reload();
                    pim.configured();
                })
            }
            ThemedControls.Button {
                text: Messages.i18n("Cancel")
                enabled: !pim.busy
                onClicked: pim.editingMail = false
            }
        }
    }

    ThemedControls.ProgressBar {
        visible: pim.busy
        Layout.fillWidth: true
        indeterminate: true
    }
    QQC2.Label {
        objectName: "pimNote"
        visible: pim.note.length > 0
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: pim.note
    }
    ClosableMessage {
        objectName: "pimProblem"
        Layout.fillWidth: true
        message: pim.problem
        type: Kirigami.MessageType.Error
        onDismissed: pim.problem = ""
    }
}
