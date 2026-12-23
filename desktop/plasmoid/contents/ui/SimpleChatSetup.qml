// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

ColumnLayout {
    id: form
    required property var setup
    required property color accent
    required property bool nativeLook
    readonly property bool ready: setup.modelNames.length > 0
    readonly property var recommended: ready ? setup.options?.chat : setup.routerDownload
    readonly property var alternatives: setup.fittingModels.filter(item => !ready || !setup.modelNames.some(
        name => setup.isLocal(setup.models[name].base_url) && setup.models[name].model === item.model))
    property string selectedModel: ""
    property bool folderOpen: false
    readonly property bool folderBusy: !!folderLoader.item?.moving || !!folderLoader.item?.changing
    function closeFolder() { folderOpen = false; folderButton.forceActiveFocus(); }
    property bool browsing: false
    function closeBrowser() { browsing = false; browseButton.forceActiveFocus(); }
    readonly property var choice: alternatives.find(item => item.model === selectedModel) || recommended
    onReadyChanged: { browsing = false; selectedModel = ""; }
    readonly property bool stronger: ready && !!setup.routerName && !!choice
        && !setup.modelNames.some(name => setup.isLocal(setup.models[name].base_url)
                                          && setup.models[name].model === choice.model)
        && setup.fittingModels.some(item => item.model === setup.models[setup.routerName]?.model
                                            && item.download_gb < choice.download_gb)
    readonly property bool canInstall: !!choice && (!setup.localOnly || (!!choice.downloaded && setup.options?.engine_download_gb === 0))
    readonly property var profile: setup.models[setup.routerName || setup.activeName]?.routing_profile
    readonly property real downloadSize: Number(choice?.downloaded ? 0 : choice?.download_gb || 0) + Number(ready ? 0 : setup.options?.engine_download_gb || 0)

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font.weight: Font.DemiBold
        text: form.setup.installingStarter ? Messages.i18n("Setting up local chat…")
            : form.ready ? Messages.i18n("Chat is ready")
            : Messages.i18n("Ask questions and do everyday tasks on this computer.")
    }
    property var providerPresets: []
    Component.onCompleted: setup.page.client.request("GET", "/models/presets", null,
        data => { providerPresets = data.presets || []; }, () => {})
    Repeater {
        model: form.setup.modelNames
        QQC2.Label {
            required property string modelData
            readonly property var entry: form.setup.models[modelData]
            readonly property var provider: form.providerPresets.find(preset =>
                !!preset.base_url && form.setup.serviceRoot(preset.base_url) === form.setup.serviceRoot(entry?.base_url))
            readonly property string modelId: entry?.model || modelData
            Layout.fillWidth: true
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            text: provider ? Messages.i18n("%1 connected · %2", provider.title, modelId)
                           : Messages.i18n("Configured · %1", modelId)
        }
    }
    QQC2.Label {
        visible: form.ready && (!!form.profile?.warm_first_text_ms || !!form.profile?.cold_first_text_ms) && !form.setup.installingStarter
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: form.profile?.cold_first_text_ms && form.profile?.warm_first_text_ms
            ? Messages.i18n("Time to first words in setup: %1 s when starting, %2 s when already loaded.",
                   (form.profile.cold_first_text_ms / 1000).toFixed(1), (form.profile.warm_first_text_ms / 1000).toFixed(1))
            : form.profile?.cold_first_text_ms ? Messages.i18n("Time to first words when starting chat: %1 s.", (form.profile.cold_first_text_ms / 1000).toFixed(1))
            : Messages.i18n("Time to first words with chat already loaded: %1 s.", ((form.profile?.warm_first_text_ms || 0) / 1000).toFixed(1))
    }
    SetupChoice {
        id: install
        objectName: "simpleLocalSetup"
        visible: !form.setup.installingStarter && form.canInstall && (!form.ready || form.stronger || (!!form.selectedModel && !!form.setup.routerName))
        enabled: !form.setup.deletingModel && !form.folderOpen
        text: form.choice?.model !== form.recommended?.model
            ? (form.ready ? Messages.i18n("Add selected model") : Messages.i18n("Set up selected local assistant"))
            : form.ready ? Messages.i18n("Add a stronger model for harder questions") : Messages.i18n("Set up recommended local assistant")
        hint: (form.downloadSize > 0
            ? Messages.i18n("%1 · %2 GB to download.", form.choice?.model || "", Number(form.downloadSize.toFixed(1)))
            : Messages.i18n("%1 is already downloaded.", form.choice?.model || "")) + " "
            + (form.ready ? Messages.i18n("Optional. Your everyday assistant will ask it for help when needed.")
                          : form.choice?.model && form.choice.model === form.setup.options?.everyday?.model
                              ? Messages.i18n("Recommended for responsive everyday chat with your graphics hardware. Setup tests it on this computer.")
                              : Messages.i18n("Runs on this computer. It can use the tools you set up to search, open apps, and create tasks."))
        symbol: form.downloadSize > 0 ? "download" : "dialog-ok"
        accent: form.accent
        nativeLook: form.nativeLook
        onClicked: {
            const body = {model:form.choice.model};
            if (form.ready) body.specialist = true;
            else body.router = true;
            form.setup.starterJob = {state:"working", message:Messages.i18n("Preparing local chat…")};
            form.setup.starterRequest("POST", "/models/starter", body);
        }
    }
    SetupChoice {
        objectName: "setupChatOnline"
        enabled: !form.folderOpen
        visible: !form.setup.localOnly && !form.setup.adding && !form.setup.setupBusy
        text: Messages.i18n("Connect with an API key")
        hint: Messages.i18n("Use Claude, OpenAI, or another provider. Chats are sent to that provider and usage may cost money.")
        symbol: "network-workgroup"
        accent: form.accent
        nativeLook: form.nativeLook
        onClicked: form.setup.adding = "online"
    }
    // Without a download that fits, a model server is the only way to chat on the user's own hardware.
    readonly property bool needsServer: !ready && !!setup.options && !canInstall && !setup.setupBusy
    SetupChoice {
        objectName: "simpleRunningModel"
        visible: form.needsServer
        enabled: !form.folderOpen
        text: Messages.i18n("Find a running local model")
        hint: Messages.i18n("Use an existing model server on this computer, such as Ollama or LM Studio.")
        symbol: "edit-find"
        accent: form.accent
        nativeLook: form.nativeLook
        onClicked: { form.setup.adding = "local"; form.setup.scan(); }
    }
    SetupChoice {
        objectName: "simpleOwnServer"
        visible: form.needsServer
        enabled: !form.folderOpen
        text: Messages.i18n("Use my own server")
        hint: Messages.i18n("A model on another computer you own: a home lab, NAS or rented server")
        symbol: "network-server"
        accent: form.accent
        nativeLook: form.nativeLook
        onClicked: form.setup.adding = "server"
    }
    ThemedControls.Button {
        objectName: "restoreRecommendedModel"
        visible: !form.setup.installingStarter && !!form.selectedModel && form.choice?.model !== form.recommended?.model
        text: Messages.i18n("Use recommendation")
        onClicked: { form.selectedModel = ""; install.forceActiveFocus(); }
    }
    ThemedControls.Button {
        id: browseButton
        objectName: "browseChatModels"
        visible: !form.setup.installingStarter && (!form.ready || !!form.setup.routerName) && form.alternatives.length > 0
        enabled: !form.setup.deletingModel && !form.folderOpen
        text: form.browsing ? Messages.i18n("Close browser") : Messages.i18n("Browse models")
        icon.name: "edit-find"
        onClicked: form.browsing = !form.browsing
    }
    Loader {
        Layout.fillWidth: true
        active: browseButton.visible && form.browsing
        visible: active
        sourceComponent: ChatModelBrowser {
            models: form.alternatives
            recommended: form.recommended
            everydayModel: form.setup.options?.everyday?.model || form.setup.options?.quick?.model || form.setup.options?.chat?.model || ""
            generalModel: form.setup.options?.chat?.model || ""
            accent: form.accent
            nativeLook: form.nativeLook
            onSelected: name => {
                form.selectedModel = name;
                form.browsing = false;
                install.forceActiveFocus();
            }
        }
    }
    ThemedControls.Button {
        id: folderButton
        objectName: "chatDownloadLocation"
        visible: !form.setup.installingStarter && form.setup.options?.ollama_supported !== false
        enabled: !form.folderBusy && !form.setup.deletingModel
        icon.name: "folder"
        text: form.folderOpen ? Messages.i18n("Close download location") : Messages.i18n("Chat download location")
        onClicked: form.folderOpen = !form.folderOpen
    }
    Loader {
        id: folderLoader
        active: form.folderOpen
        visible: active
        Layout.fillWidth: true
        sourceComponent: DownloadFolder {
            kind: "models"
            page: form.setup.page
            nativeLook: form.nativeLook
            accent: form.accent
            onMoved: form.setup.optionsStale()
        }
    }
    QQC2.Label {
        visible: !form.ready && !!form.setup.options && !form.canInstall && !form.setup.installingStarter
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: form.setup.localOnly ? Messages.i18n("Downloads are turned off. You can use a model that is already on this computer.")
                                   : (form.setup.options?.ollama_supported === false
                ? Messages.i18n("Happy Bot can’t install a model on this computer itself. Connect one you run, or an online service.")
                : Messages.i18n("A local download won’t fit this computer right now. Connect a model you run, or an online service."))
    }
    QQC2.Label {
        objectName: "simpleSetupProgress"
        visible: form.setup.installingStarter || form.setup.starterJob.state === "failed"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: form.setup.starterJob.message || ""
    }
    ThemedControls.ProgressBar {
        Layout.fillWidth: true
        visible: form.setup.installingStarter
        indeterminate: !form.setup.starterJob.total
        to: Math.max(1, form.setup.starterJob.total || 1)
        value: form.setup.starterJob.completed || 0
    }
    ThemedControls.Button {
        visible: form.setup.installingStarter
        text: Messages.i18n("Stop setup")
        onClicked: form.setup.starterRequest("POST", "/models/starter/stop", {})
    }
    InstalledChatModels {
        enabled: !form.folderOpen
        Layout.fillWidth: true
        setup: form.setup
        accent: form.accent
        nativeLook: form.nativeLook
    }
}
