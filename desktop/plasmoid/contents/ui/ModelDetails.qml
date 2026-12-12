/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * One AI's own settings, opened under its row with that row's "Settings"
 * button: in "Your models" on the setup wizard's Chat step (SetupModels.qml,
 * below LocalEngine.qml for a model on Happy Bot's own engine) and in
 * Settings → Advanced (AdvancedModels.qml).
 *
 * Fields map one to one onto the `models.<name>` entry in
 * src/happy_bot/settings.py: address (`base_url`), model id (`model`), API
 * key (`api_key`), extra request headers (`headers`), context window
 * (`context_window`, in tokens), whether it accepts images (`vision`), how
 * much a reasoning model thinks before answering (`thinking`: the model's
 * default, off, or one of the levels it offers, read from
 * `GET /models/thinking`; a server that does not list them gets the usual
 * ones) and the longest reply (`max_reply_tokens`, 0 for no limit), then
 * how it is used in the list: whether it hands long requests to the next AI
 * (`hand_over_long`, src/happy_bot/ask_stream.py) and, for an AI that costs
 * money, its prices per million tokens (`input_price`, `output_price`) and
 * its monthly limit (`monthly_cap`, src/happy_bot/spend.py) with what it has
 * cost this month (`spent`, from `GET /spend`, given by SetupModels.qml).
 * Each change is saved as soon as a field is left; the daemon validates it,
 * and a refused value snaps back with the daemon's message. "Saved." or the
 * problem also shows at the top of these settings (`status`), beside what
 * was changed, not only at the top of the page.
 *
 * What is shown depends on the kind of AI. On Happy Bot's own engine
 * (`engine`, given by SetupModels.qml from LocalEngine.qml): the address and
 * model id are shown but not editable (changing them would detach it from
 * the engine), and the context window is the engine's context size, set
 * above. Only an AI that is online (`online`) shows prices and a monthly
 * limit; the API key shows for an online AI, the user's own server
 * (`ownServer`, which may need one) or any AI that already has one stored.
 *
 * The API key and header values are secrets. The daemon never sends them:
 * a stored key arrives as `null`, shown as "stored", and typing a new one
 * replaces it; "Remove key" stores an empty key. Header values work the same
 * way through PairsEditor.qml. This component keeps no state of its own.
 */
Kirigami.FormLayout {
    id: section

    property bool showHandoff: true
    property bool showRoutingHint: false
    required property var page
    required property string name
    property string spent: ""
    property bool online: false
    property bool engine: false  // on Happy Bot's own engine (LocalEngine.qml shows its settings above)
    property bool ownServer: false  // the user's own server, which may need a key
    property string status: ""
    property bool statusIsError: false

    readonly property var model: (page.settings && page.settings.models[name]) || null
    readonly property bool keySaved: model?.api_key === null
    readonly property bool keyEditable: !engine && (online || ownServer || keySaved)
    readonly property bool priced: model !== null && (model.input_price > 0 || model.output_price > 0)
    // The thinking levels this model offers (GET /models/thinking): its own, or the usual ones.
    property var thinking: ({levels: ["off", "low", "medium", "high"], default: "", known: false})
    function loadThinking() {
        page.client.request("GET", "/models/thinking?name=" + encodeURIComponent(name), null,
                            data => { section.thinking = data; }, () => {});
    }
    Component.onCompleted: loadThinking()
    // A different model id may think differently: ask again once it is saved.
    readonly property string modelId: model?.model ?? ""
    onModelIdChanged: if (modelId) loadThinking()
    function levelName(level) {
        return {off: Messages.i18n("Off: answer straight away"), low: Messages.i18n("Low"), medium: Messages.i18n("Medium"), high: Messages.i18n("High"),
                xhigh: Messages.i18n("Extra high"), max: Messages.i18n("Maximum"), minimal: Messages.i18n("Minimal")}[level] || level;
    }
    readonly property var thinkingChoices: [""].concat(thinking.levels || [])

    function update(key, value) {
        if (!section.model || section.model[key] === value) {
            return;
        }
        const name = section.name;
        section.status = "";
        section.page.save(function(settings) { settings.models[name][key] = value; },
                          () => { section.status = Messages.i18n("Saved."); section.statusIsError = false; },
                          message => { section.status = message; section.statusIsError = true; });
    }

    ClosableMessage {
        objectName: "modelSettingsStatus"
        Layout.fillWidth: true
        message: section.status
        type: section.statusIsError ? Kirigami.MessageType.Error : Kirigami.MessageType.Positive
        onDismissed: section.status = ""
    }

    QQC2.Label {
        visible: section.online
        Layout.fillWidth: true
        Layout.maximumWidth: Math.min(section.width, Kirigami.Units.gridUnit * 24)
        wrapMode: Text.Wrap
        text: Messages.i18n("This AI is online: whatever Happy Bot reads for a request, such as your clipboard or a file, is sent to it.")
    }

    ThemedControls.TextField {
        objectName: "modelAddress"
        Kirigami.FormData.label: Messages.i18n("Address:")
        Layout.fillWidth: true
        readOnly: section.engine
        text: section.model ? section.model.base_url : ""
        placeholderText: "https://api.example.com/v1"
        onEditingFinished: section.update("base_url", text.trim())
    }

    ThemedControls.TextField {
        objectName: "modelId"
        Kirigami.FormData.label: Messages.i18n("Model:")
        Layout.fillWidth: true
        readOnly: section.engine
        text: section.model ? section.model.model : ""
        onEditingFinished: section.update("model", text.trim())
    }

    RowLayout {
        objectName: "modelKeyRow"
        visible: section.keyEditable
        Layout.fillWidth: true
        Kirigami.FormData.label: Messages.i18n("API key:")
        spacing: Kirigami.Units.smallSpacing

        ThemedControls.PasswordField {
            Layout.fillWidth: true
            placeholderText: section.model && section.model.api_key === null
                ? Messages.i18n("Stored; type to replace") : Messages.i18n("None")
            onEditingFinished: {
                if (text.length > 0) {
                    section.update("api_key", text);
                    text = "";
                }
            }
        }

        ThemedControls.Button {
            visible: section.keySaved
            text: Messages.i18n("Remove key")
            icon.name: "edit-clear"
            onClicked: section.update("api_key", "")
        }
    }

    PairsEditor {
        Layout.fillWidth: true
        Kirigami.FormData.label: Messages.i18n("Extra headers:")
        Kirigami.FormData.labelAlignment: Qt.AlignTop
        pairs: section.model ? section.model.headers : ({})
        namePlaceholder: Messages.i18n("Header")
        onEdited: changed => {
            const name = section.name;
            section.page.save(function(settings) { settings.models[name].headers = changed; });
        }
    }

    QQC2.Label {
        objectName: "engineContextWindow"
        visible: section.engine
        Kirigami.FormData.label: Messages.i18n("Context window:")
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("%1 tokens, the engine's context size above",
                   Number(section.model?.context_window ?? 0).toLocaleString(Qt.locale(), "f", 0))
    }

    ThemedControls.SpinBox {
        objectName: "modelContextWindow"
        visible: !section.engine
        wheelEnabled: false  // scrolling the page must not change it (KDE's style turns the wheel on)
        Kirigami.FormData.label: Messages.i18n("Context window:")
        Layout.minimumWidth: Kirigami.Units.gridUnit * 9
        editable: true
        from: 0
        to: 10000000
        stepSize: 1024
        value: section.model ? section.model.context_window : 0
        textFromValue: (value, locale) => value > 0 ? Messages.i18n("%1 tokens", Number(value).toLocaleString(locale, "f", 0)) : Messages.i18n("Unknown")
        valueFromText: (text, locale) => { const tokens = parseInt(String(text).replace(/[^0-9]/g, "")); return tokens > 0 ? Math.max(1024, tokens) : 0; }
        onValueModified: section.update("context_window", value)
    }

    SetupCheckBox {
        Kirigami.FormData.label: Messages.i18n("Images:")
        text: Messages.i18n("This AI can look at pictures")
        checked: section.model ? section.model.vision : false
        onToggled: section.update("vision", checked)
    }

    ThemedControls.TextField {
        objectName: "routingHint-" + section.name
        visible: section.showRoutingHint
        Kirigami.FormData.label: Messages.i18n("Routing hint (optional):")
        Accessible.name: Messages.i18n("Routing hint for %1", section.name)
        Layout.fillWidth: true
        placeholderText: Messages.i18n("For example, debugging code or comparing long documents")
        maximumLength: 300
        text: section.model?.routing_hint || ""
        onEditingFinished: if (section.showRoutingHint) section.update("routing_hint", text.trim())
    }

    AssistantComboBox {
        objectName: "modelThinking"
        Kirigami.FormData.label: Messages.i18n("Thinking:")
        Layout.minimumWidth: Kirigami.Units.gridUnit * 12
        Accessible.name: Messages.i18n("How much this AI thinks before answering")
        model: section.thinkingChoices.map(level => level
            ? section.levelName(level)
            : (section.thinking.default ? Messages.i18n("The model's default (%1)", section.levelName(section.thinking.default))
                                        : Messages.i18n("The model's default")))
        currentIndex: Math.max(0, section.thinkingChoices.indexOf(section.model?.thinking || ""))
        onActivated: index => section.update("thinking", section.thinkingChoices[index])
    }

    QQC2.Label {
        Layout.fillWidth: true
        Layout.maximumWidth: Math.min(section.width, Kirigami.Units.gridUnit * 24)
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        text: Messages.i18n("Reasoning models think before they answer: better for hard questions, slower for everyday desktop requests. Off answers straight away.")
    }

    ThemedControls.SpinBox {
        objectName: "modelLongestReply"
        wheelEnabled: false  // scrolling the page must not change it (KDE's style turns the wheel on)
        Kirigami.FormData.label: Messages.i18n("Longest reply:")
        Layout.minimumWidth: Kirigami.Units.gridUnit * 9
        editable: true
        from: 0
        to: 1000000
        stepSize: 512
        value: section.model?.max_reply_tokens ?? 0
        textFromValue: (value, locale) => value > 0 ? Messages.i18n("%1 tokens", Number(value).toLocaleString(locale, "f", 0)) : Messages.i18n("No limit")
        valueFromText: (text, locale) => { const tokens = parseInt(String(text).replace(/[^0-9]/g, "")); return tokens > 0 ? tokens : 0; }
        onValueModified: section.update("max_reply_tokens", value)
    }

    SetupCheckBox {
        visible: section.showHandoff
        Kirigami.FormData.label: Messages.i18n("Long requests:")
        text: Messages.i18n("Hand them to the next AI in the list")
        checked: section.model ? section.model.hand_over_long : false
        onToggled: section.update("hand_over_long", checked)
    }

    QQC2.Label {
        Layout.fillWidth: true
        Layout.maximumWidth: Math.min(section.width, Kirigami.Units.gridUnit * 24)
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        visible: section.showHandoff
        text: Messages.i18n("After four model replies that still need tools, the next available model continues with the results so far. Each model has its own handoff setting. The last one uses the normal step limit.")
    }

    component Price: ThemedControls.TextField {
        required property string field

        Layout.maximumWidth: Kirigami.Units.gridUnit * 6
        inputMethodHints: Qt.ImhFormattedNumbersOnly
        validator: DoubleValidator { bottom: 0; top: 10000; decimals: 4 }
        text: section.model ? String(section.model[field] || 0) : "0"
        onEditingFinished: section.update(field, Number(text) || 0)
    }

    RowLayout {
        objectName: "modelPrices"
        visible: section.online
        Kirigami.FormData.label: Messages.i18n("Price per million tokens:")
        spacing: Kirigami.Units.smallSpacing

        QQC2.Label { text: Messages.i18n("in") }
        Price { field: "input_price" }
        QQC2.Label { text: Messages.i18n("out") }
        Price { field: "output_price" }
    }

    SetupCheckBox {
        visible: section.online && !section.priced
        text: Messages.i18n("This model has no token charge")
        checked: section.model?.free_to_use === true
        onToggled: section.update("free_to_use", checked)
    }

    RowLayout {
        objectName: "modelMonthlyLimit"
        visible: section.online
        Kirigami.FormData.label: Messages.i18n("Monthly limit:")
        spacing: Kirigami.Units.smallSpacing

        ThemedControls.TextField {
            Layout.maximumWidth: Kirigami.Units.gridUnit * 6
            enabled: section.priced
            validator: DoubleValidator { bottom: 0; top: 1000000; decimals: 2 }
            text: section.model ? String(section.model.monthly_cap || 0) : "0"
            onEditingFinished: section.update("monthly_cap", Number(text) || 0)
        }

        QQC2.Label {
            text: section.spent.length > 0 ? Messages.i18n("This month: %1", section.spent) : ""
            opacity: 0.7
        }
    }

    QQC2.Label {
        visible: section.online
        Layout.fillWidth: true
        Layout.maximumWidth: Math.min(section.width, Kirigami.Units.gridUnit * 24)
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
        text: section.priced
            ? Messages.i18n("Once this AI has cost this much in a month, requests skip it and go to the next AI. 0 means no limit.")
            : Messages.i18n("Enter its prices to keep track of what it costs and to set a monthly limit.")
    }
}
