// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

// Connect to a compatible model service by its API base URL and model ID.
Kirigami.FormLayout {
    Layout.fillWidth: true
    id: form
    required property color accent
    required property bool nativeLook
    required property bool busy
    required property bool manualOrder
    required property bool localOnly
    signal submitted(var body, string job)

    ThemedControls.TextField {
        id: address
        Kirigami.FormData.label: Messages.i18n("Address:")
        Layout.fillWidth: true
        objectName: "modelServerAddress"
        placeholderText: form.localOnly ? "http://127.0.0.1:8080/v1" : Messages.i18n("Base URL including the API path")
    }

    ThemedControls.TextField {
        id: modelId
        objectName: "modelServerId"
        Kirigami.FormData.label: Messages.i18n("Model:")
        Layout.fillWidth: true
        placeholderText: Messages.i18n("The model's id, as the service names it")
    }

    ThemedControls.PasswordField {
        id: apiKey
        objectName: "modelServerKey"
        Kirigami.FormData.label: Messages.i18n("API key:")
        Layout.fillWidth: true
        placeholderText: Messages.i18n("Leave empty if the service needs none")
    }

    SetupCheckBox {
        id: manualFirst
        objectName: "defaultModelCheckBox"
        accent: form.accent
        nativeLook: form.nativeLook
        visible: form.manualOrder
        text: Messages.i18n("Use as my default model")
        checked: true
    }

    SetupButton {
        objectName: "submitModelConnection"
        accent: form.accent
        nativeLook: form.nativeLook
        primary: true
        text: form.busy ? Messages.i18n("Adding and testing…") : Messages.i18n("Add and test")
        icon.name: "list-add"
        enabled: !form.busy && /^https?:\/\/.+/.test(address.text.trim()) && modelId.text.trim().length > 0
        onClicked: {
            form.submitted({base_url: address.text.trim(), model: modelId.text.trim(), api_key: apiKey.text},
                           form.manualOrder && manualFirst.checked ? "main" : "none");
            apiKey.text = "";
        }
    }
}
