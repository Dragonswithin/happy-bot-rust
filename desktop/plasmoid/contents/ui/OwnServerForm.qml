/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * "Use my own server" in model setup (SetupModels.qml): a model running on
 * another computer the user owns, such as a home lab, a NAS or a rented
 * server, on the home network, over a VPN or on the internet.
 *
 * The user types only the server's address as they know it
 * (`192.168.1.50:11434`, `ai.example.com`, or a full URL) and a key if it
 * needs one. "Find models" asks the daemon to work out the API address and
 * list the server's models (`POST /models/own-server`,
 * src/happy_bot/own_server.py); the user picks one from the list. A failure
 * says what to check. Plain http to an internet address is shown with a
 * warning and needs "Connect without encryption" ticked before it can be
 * added. "Add and test" emits `submitted` with the found address, the model
 * and `own_server: true`, which makes it count as private like this computer
 * (src/happy_bot/network.py); the owner adds and tests it as for any model.
 * `client` is the page's daemon client.
 */
ColumnLayout {
    id: form
    required property var client
    required property color accent
    required property bool nativeLook
    required property bool busy
    required property bool manualOrder
    signal submitted(var body, string job)

    property bool finding: false
    property var found: null  // {base_url, models, unencrypted}
    property string problem: ""
    spacing: Kirigami.Units.smallSpacing

    function find() {
        finding = true;
        found = null;
        problem = "";
        client.request("POST", "/models/own-server", {address: address.text, api_key: apiKey.text}, data => {
            form.finding = false;
            form.found = data;
        }, data => {
            form.finding = false;
            form.problem = data.error || Messages.i18n("The server could not be reached.");
        });
    }

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("A model running on another computer you own: a home lab, NAS or rented server. Happy Bot treats it as private, like this computer, so it works with Local only.")
    }

    Kirigami.FormLayout {
        Layout.fillWidth: true
        ThemedControls.TextField {
            id: address
            objectName: "ownServerAddress"
            Kirigami.FormData.label: Messages.i18n("Server address:")
            Layout.fillWidth: true
            placeholderText: Messages.i18n("192.168.1.50:11434 or ai.example.com")
            onTextChanged: form.found = null
            onAccepted: if (findButton.enabled) form.find()
        }
        ThemedControls.PasswordField {
            id: apiKey
            objectName: "ownServerKey"
            Kirigami.FormData.label: Messages.i18n("API key:")
            Layout.fillWidth: true
            placeholderText: Messages.i18n("Leave empty if the server needs none")
        }
    }
    RowLayout {
        SetupButton {
            id: findButton
            objectName: "findOwnServerModels"
            accent: form.accent
            nativeLook: form.nativeLook
            primary: !form.found
            icon.name: "edit-find"
            text: form.finding ? Messages.i18n("Looking…") : Messages.i18n("Find models")
            enabled: !form.finding && !form.busy && address.text.trim().length > 0
            onClicked: form.find()
        }
        ThemedControls.BusyIndicator {
            running: form.finding
            visible: running
            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
        }
    }

    ClosableMessage {
        objectName: "ownServerProblem"
        Layout.fillWidth: true
        message: form.problem
        type: Kirigami.MessageType.Error
        onDismissed: form.problem = ""
    }

    // The server answered: pick a model.
    ColumnLayout {
        objectName: "ownServerFound"
        visible: !!form.found
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18np("Found 1 model at %2.", "Found %1 models at %2.", form.found?.models?.length || 0, form.found?.base_url || "")
        }
        AssistantComboBox {
            id: modelChoice
            objectName: "ownServerModel"
            Layout.fillWidth: true
            nativeLook: form.nativeLook
            accent: form.accent
            Accessible.name: Messages.i18n("Model on your server")
            model: form.found?.models || []
        }
        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: form.found?.unencrypted === true
            type: Kirigami.MessageType.Warning
            text: Messages.i18n("This server is on the internet without encryption (http): anyone on the way could read your chats and its key. Use https, or reach it through a VPN such as Tailscale or WireGuard.")
        }
        SetupCheckBox {
            id: unencrypted
            objectName: "allowUnencrypted"
            visible: form.found?.unencrypted === true
            accent: form.accent
            nativeLook: form.nativeLook
            text: Messages.i18n("Connect without encryption anyway")
        }
        SetupCheckBox {
            id: makeDefault
            visible: form.manualOrder
            accent: form.accent
            nativeLook: form.nativeLook
            text: Messages.i18n("Use as my default model")
            checked: true
        }
        SetupButton {
            objectName: "addOwnServerModel"
            accent: form.accent
            nativeLook: form.nativeLook
            primary: true
            icon.name: "list-add"
            text: form.busy ? Messages.i18n("Adding and testing…") : Messages.i18n("Add and test")
            enabled: !form.busy && modelChoice.currentIndex >= 0 && (form.found?.unencrypted !== true || unencrypted.checked)
            onClicked: form.submitted({base_url: form.found.base_url, model: modelChoice.currentText, api_key: apiKey.text,
                                       own_server: true, allow_unencrypted: unencrypted.checked},
                                      form.manualOrder && makeDefault.checked ? "main" : "none")
        }
    }

    Kirigami.Separator { Layout.fillWidth: true; Layout.topMargin: Kirigami.Units.smallSpacing }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Can't connect? Make sure the model server listens on the network, not only on itself (for Ollama, set OLLAMA_HOST=0.0.0.0), that its firewall allows the port, and, away from home, that your VPN is on.")
    }
}
