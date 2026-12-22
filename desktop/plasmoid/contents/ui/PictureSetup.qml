/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The setup wizard's Image generation step (FirstRunSetup.qml): making pictures in chat and from the
 * start screen, through one image service (src/happy_bot/pictures.py; `/pictures` routes in
 * picture_routes.py).
 *
 * When picture making is off it offers, best first: "Set it up for me" (`mode` "local": Happy Bot's own
 * generator, picture_setup.py; the models the reviewed list offers for this computer's size,
 * picture_catalog.py, each with what it can do, its licence in plain words, its download size and
 * whether it fits, the list's suggestion picked until the user picks another; a warning when the
 * processor would draw; the setup's progress and first picture follow, `POST`/`GET /pictures/local`;
 * when this computer cannot run it, why not), "Connect my own generator" (`mode` "own": an OpenAI-images
 * server such as stable-diffusion.cpp or LocalAI, ComfyUI or AUTOMATIC1111/Forge, here or on the home
 * network) and "Use an online service" (`mode` "online": OpenAI, Google, OpenRouter or another service
 * with the OpenAI images API, with the user's key, a monthly spending limit and, for a service that does
 * not report costs, a price per picture). Both forms "Test" the service without making a picture
 * (`POST /pictures/check`), can "Make a test picture" (`POST /pictures/test`; online, it costs what a
 * picture costs) and save it (`POST /pictures`). When picture making is on it says which service, what it
 * cost this month, and offers family-safe pictures (on by default; an adult can turn it off), the picture
 * settings with their recommended values (`recommended`: quality, keeping stray text out, detailed
 * descriptions in chat), the monthly limit for an online service, "Use recommended settings", Change and
 * Turn off, "A better picture model for this computer is available" when the list suggests one not yet
 * downloaded (`local.suggestion`), and, when Happy Bot's own generator is installed, "Remove the generator…", which asks once
 * and then deletes it with its downloads (`POST /pictures/local/remove`). `configured` and `turnedOff` tell the wizard. `page` is the wizard's DaemonSettings.qml
 * store; its client makes the requests.
 */
ColumnLayout {
    id: setup
    required property var page
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    signal configured()
    signal turnedOff()

    property var info: null  // GET /pictures
    property string mode: ""  // "", "local", "own" or "online"
    property string problem: ""
    property bool busy: false
    property int changes: 0  // answered requests, so that `load` can tell when one overtook it
    property bool tested: false
    property string testDetail: ""
    property var sample: []
    property string localModel: ""  // the model picked; the list's suggestion for this computer until then
    readonly property var localModels: info?.local?.models || []
    readonly property string pickedModel: localModel || (localModels.find(item => item.recommended)?.id || "")
    property bool confirmRemove: false  // "Remove the generator" asks once before deleting its downloads
    property var job: ({state: "idle", message: ""})
    readonly property bool working: job.state === "working"
    readonly property var ownKinds: [
        {service: "openai", label: Messages.i18n("OpenAI images API (stable-diffusion.cpp, LocalAI…)"), placeholder: "http://192.168.1.20:1234"},
        {service: "comfyui", label: Messages.i18n("ComfyUI"), placeholder: "http://192.168.1.20:8188"},
        {service: "automatic1111", label: Messages.i18n("AUTOMATIC1111 or Forge"), placeholder: "http://192.168.1.20:7860"},
    ]
    readonly property var onlineKinds: [
        {service: "openai", label: Messages.i18n("OpenAI"), keys: "https://platform.openai.com/api-keys", reports: true},
        {service: "google", label: Messages.i18n("Google (Gemini)"), keys: "https://aistudio.google.com/apikey", reports: true},
        {service: "openrouter", label: Messages.i18n("OpenRouter"), keys: "https://openrouter.ai/settings/keys", reports: true},
        {service: "other", label: Messages.i18n("Another service (OpenAI images API)"), keys: "", reports: false},
    ]
    readonly property var current: mode === "own" ? ownKinds[ownKind.currentIndex]
                                  : mode === "online" ? onlineKinds[onlineKind.currentIndex] : null
    readonly property string service: !current ? "" : current.service === "other" ? "openai" : current.service
    spacing: Kirigami.Units.largeSpacing

    function load() {
        const before = changes;
        page.client.request("GET", "/pictures", null, data => {
            if (before !== setup.changes) {  // read before a change, answered after it
                setup.load();
                return;
            }
            setup.info = data;
            if (data.setup) setup.job = data.setup;
        }, data => { setup.problem = data.error || Messages.i18n("Could not read picture making."); });
    }
    function request(method, path, body, done) {
        busy = true;
        problem = "";
        page.client.request(method, path, body, data => { setup.busy = false; setup.changes++; done(data); },
                            data => { setup.busy = false; setup.problem = data.error || Messages.i18n("That did not work."); });
    }
    function fields() {
        const body = {service: setup.service, url: address.text.trim(), model: modelField.text.trim(),
                      api_key: key.text || null, own_server: mode === "own"};
        if (mode === "online") {
            body.monthly_cap = Number(cap.text) || 0;
            body.price = current.reports ? 0 : Number(price.text) || 0;
            if (current.service !== "other" && !body.url) body.url = setup.info?.services?.[setup.service]?.url || "";
        }
        return body;
    }
    function choose(newMode) {
        mode = newMode;
        problem = "";
        tested = false;
        sample = [];
        key.text = "";
        address.text = "";
        modelField.text = "";
        refreshDefaults();
    }
    function refreshDefaults() {
        if (mode === "online" && current) {
            address.text = current.service === "other" ? "" : (setup.info?.services?.[setup.service]?.url || "");
            modelField.text = current.service === "other" ? "" : (setup.info?.services?.[setup.service]?.model || "");
        }
        tested = false;
    }
    function check() {
        request("POST", "/pictures/check", fields(), data => { setup.tested = true; setup.testDetail = data.detail || ""; });
    }
    function testPicture() {
        request("POST", "/pictures/test", fields(), data => { setup.sample = data.pictures || []; setup.tested = true; });
    }
    function save() {
        request("POST", "/pictures", Object.assign(fields(), {family_safe: familySafe.checked}), data => {
            setup.info = data;
            setup.mode = "";
            setup.page.reload();
            setup.configured();
        });
    }
    function turnOff() {
        request("POST", "/pictures", {enabled: false}, data => {
            setup.info = data;
            setup.page.reload();
            setup.turnedOff();
        });
    }
    function setFamilySafe(on) {
        setOption({family_safe: on});
    }
    function setOption(change) {  // one or more of the picture settings, saved at once
        request("POST", "/pictures", change, data => {
            setup.info = data;
            setup.page.reload();
            setup.page.report(Messages.i18n("Saved."), false);
        });
    }
    function qualityHint() {
        const service = info?.service || "";
        if (service === "local") return Messages.i18n("Higher detail takes twice the steps: a little cleaner, about twice as long. These fast models change little.");
        if (service === "openai" && !info?.own_server) return Messages.i18n("Higher detail uses OpenAI's high quality: about four times the price of a picture.");
        if (service === "google" || service === "openrouter") return Messages.i18n("Higher detail asks for 2K pictures: larger, and they cost more.");
        if (service === "comfyui" || service === "automatic1111") return Messages.i18n("Higher detail takes 50 steps instead of 25: slower.");
        return Messages.i18n("Higher detail asks the generator for more detail where it can.");
    }
    readonly property bool atRecommended: !!info && Object.keys(info.recommended || {}).every(key => info[key] === info.recommended[key])
    function removeLocal() {
        request("POST", "/pictures/local/remove", {delete_downloads: true}, data => {
            setup.info = data;
            setup.confirmRemove = false;
            setup.page.reload();
            if (!data.enabled) setup.turnedOff();
        });
    }
    function installLocal() {
        request("POST", "/pictures/local", {model: setup.pickedModel}, data => { setup.job = data; });
    }
    function sizeName(size) {
        return {cpu: Messages.i18n("no graphics card for pictures"), small: Messages.i18n("a small graphics card"),
                middle: Messages.i18n("a mid-sized graphics card"), large: Messages.i18n("a large graphics card")}[size] || size;
    }
    function modelLine(item) {
        return item.title + (item.recommended ? Messages.i18n(" (recommended)") : "") + " — " + item.about + " "
            + (item.licence.free ? Messages.i18n("Free for any use (%1).", item.licence.name)
                                 : Messages.i18n("%1: %2", item.licence.name, item.licence.terms)) + " "
            + (item.downloaded ? Messages.i18n("Already downloaded.") : Messages.i18n("About %1 GB to download.", item.download_gb))
            + (item.fits ? "" : " " + Messages.i18n("Needs more graphics memory than this computer has."));
    }
    function serviceName() {
        const service = info?.service || "";
        if (service === "local") {
            const model = (info?.local?.models || []).find(item => item.id === info?.model);
            return Messages.i18n("Happy Bot's own generator (%1)", model ? model.title : info?.model || "");
        }
        const names = {openai: info?.own_server ? Messages.i18n("your generator at %1", info?.url) : (info?.url || "").indexOf("api.openai.com") >= 0 ? "OpenAI" : info?.url,
                       google: "Google", openrouter: "OpenRouter", comfyui: Messages.i18n("ComfyUI at %1", info?.url),
                       automatic1111: Messages.i18n("AUTOMATIC1111 at %1", info?.url)};
        return names[service] || service;
    }
    Component.onCompleted: load()
    Timer {
        interval: 2000
        repeat: true
        running: setup.working && setup.visible
        onTriggered: setup.page.client.request("GET", "/pictures/local", null, data => {
            const finished = setup.working && data.state === "done";
            setup.job = data;
            if (finished) {
                setup.page.reload();
                setup.load();
                setup.mode = "";
                setup.configured();
            }
        }, () => {})
    }

    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Messages.i18n("Make pictures by describing them, in chat (\"draw a fox reading a book\"), by changing a picture you attach, or with \"Make a picture\" on Home.")
    }

    // On: which service, its cost, family-safe, and the ways to change it.
    ColumnLayout {
        objectName: "picturesOn"
        visible: !!setup.info?.enabled && setup.mode === "" && !setup.working
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font.weight: Font.DemiBold
            text: Messages.i18n("Picture making is on, with %1.", setup.serviceName())
        }
        QQC2.Label {
            objectName: "pictureSpending"
            visible: !setup.info?.own_server
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            opacity: 0.8
            text: setup.info?.spent === null
                ? (setup.info?.monthly_cap || 0) > 0
                    ? Messages.i18n("This month’s spending is unknown. Picture generation is paused until Happy Bot can check your limit.")
                    : Messages.i18n("This month’s spending is unknown.")
                : (setup.info?.monthly_cap || 0) > 0
                ? Messages.i18n("This month: %1 of your %2 limit.", Number(setup.info?.spent || 0).toFixed(2), Number(setup.info.monthly_cap).toFixed(2))
                : Messages.i18n("This month: %1 (no limit set).", Number(setup.info?.spent || 0).toFixed(2))
        }
        RowLayout {
            objectName: "betterModel"
            visible: !!setup.info?.local?.suggestion && setup.info?.service === "local"
            Layout.fillWidth: true
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("A better picture model for this computer is available: %1.",
                           (setup.localModels.find(item => item.id === setup.info?.local?.suggestion) || {}).title || "")
            }
            ThemedControls.Button {
                text: Messages.i18n("Show me")
                onClicked: { setup.localModel = setup.info.local.suggestion; setup.mode = "local"; }
            }
        }
        PicturesCard {
            objectName: "localFirstPicture"
            visible: setup.job.state === "done" && !!setup.job.picture
            Layout.fillWidth: true
            pictures: setup.job.picture ? [setup.job.picture] : []
            client: setup.page.client
            nativeLook: setup.nativeLook
            accent: setup.accent
        }
        RowLayout {
            ThemedControls.Switch {
                id: onSwitch
                objectName: "familySafeOn"
                checked: setup.info?.family_safe !== false
                enabled: !setup.busy
                onToggled: setup.setFamilySafe(checked)
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("Family-safe pictures: refuse sexual, nude, gory or graphically violent pictures")
            }
        }
        // Picture settings, each with its recommended value (like a chat model's Settings).
        Kirigami.FormLayout {
            objectName: "pictureSettings"
            Layout.fillWidth: true
            enabled: !setup.busy
            AssistantComboBox {
                id: qualityBox
                objectName: "pictureQuality"
                Kirigami.FormData.label: Messages.i18n("Quality:")
                nativeLook: setup.nativeLook
                accent: setup.accent
                model: [Messages.i18n("Standard (recommended)"), Messages.i18n("Higher detail")]
                currentIndex: setup.info?.quality === "higher" ? 1 : 0
                onActivated: index => setup.setOption({quality: index === 1 ? "higher" : "standard"})
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font: Kirigami.Theme.smallFont
                opacity: 0.8
                text: setup.qualityHint()
            }
            ThemedControls.Switch {
                objectName: "avoidText"
                Kirigami.FormData.label: Messages.i18n("Stray text:")
                text: Messages.i18n("Keep made-up lettering and signatures out (recommended)")
                checked: setup.info?.avoid_text !== false
                onToggled: setup.setOption({avoid_text: checked})
            }
            ThemedControls.Switch {
                objectName: "detailedPrompts"
                Kirigami.FormData.label: Messages.i18n("In chat:")
                text: Messages.i18n("The AI writes a full description of the picture (recommended)")
                checked: setup.info?.detailed_prompts !== false
                onToggled: setup.setOption({detailed_prompts: checked})
            }
            RowLayout {
                visible: !setup.info?.own_server
                Kirigami.FormData.label: Messages.i18n("Monthly limit:")
                ThemedControls.TextField {
                    id: limitField
                    objectName: "pictureLimit"
                    inputMethodHints: Qt.ImhFormattedNumbersOnly
                    placeholderText: Messages.i18n("No limit")
                    text: (setup.info?.monthly_cap || 0) > 0 ? String(setup.info.monthly_cap) : ""
                }
                ThemedControls.Button {
                    objectName: "pictureLimitSave"
                    text: Messages.i18n("Save")
                    onClicked: setup.setOption({monthly_cap: Number(limitField.text) || 0})
                }
            }
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("Stray text: small models often invent lettering or a signature; Happy Bot asks them not to unless your description asks for words. Turn it off if you want them to decide.")
        }
        ThemedControls.Button {
            objectName: "pictureRecommended"
            text: Messages.i18n("Use recommended settings")
            icon.name: "edit-undo"
            enabled: !setup.atRecommended && !setup.busy
            onClicked: setup.setOption(setup.info.recommended)
        }
        RowLayout {
            ThemedControls.Button {
                text: Messages.i18n("Change…")
                icon.name: "configure"
                onClicked: setup.mode = "choose"
            }
            ThemedControls.Button {
                objectName: "turnOffPictures"
                text: Messages.i18n("Turn off picture making")
                icon.name: "edit-delete-remove"
                enabled: !setup.busy
                onClicked: setup.turnOff()
            }
        }
        ThemedControls.Button {
            objectName: "removeGenerator"
            visible: !!setup.info?.local?.installed && !setup.confirmRemove
            text: Messages.i18n("Remove the generator…")
            icon.name: "edit-delete"
            onClicked: setup.confirmRemove = true
        }
        RowLayout {
            visible: setup.confirmRemove
            Layout.fillWidth: true
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("Remove Happy Bot's picture generator and delete its downloaded models (about 9 GB)? Pictures already made are kept.")
            }
            ThemedControls.Button {
                objectName: "removeGeneratorYes"
                text: Messages.i18n("Remove")
                icon.name: "edit-delete"
                enabled: !setup.busy
                onClicked: setup.removeLocal()
            }
            ThemedControls.Button {
                text: Messages.i18n("Keep it")
                onClicked: setup.confirmRemove = false
            }
        }
    }

    // Off (or changing): the ways to start, best first.
    ColumnLayout {
        objectName: "pictureChoices"
        visible: !!setup.info && !setup.working && ((!setup.info.enabled && setup.mode === "") || setup.mode === "choose")
        Layout.fillWidth: true
        spacing: Kirigami.Units.largeSpacing
        SetupChoice {
            objectName: "pictureLocal"
            enabled: !!setup.info?.local?.ok
            text: Messages.i18n("Set it up for me")
            hint: setup.info?.local?.ok
                ? Messages.i18n("Free and private: Happy Bot installs a picture generator on this computer (about 10 GB)")
                : (setup.info?.local?.problem || "")
            symbol: "download"
            accent: setup.accent
            nativeLook: setup.nativeLook
            onClicked: { setup.mode = "local"; setup.problem = ""; }
        }
        SetupChoice {
            objectName: "pictureOwn"
            text: Messages.i18n("Connect my own generator")
            hint: Messages.i18n("One you run here or on your home network: stable-diffusion.cpp, LocalAI, ComfyUI, AUTOMATIC1111")
            symbol: "network-server"
            accent: setup.accent
            nativeLook: setup.nativeLook
            onClicked: setup.choose("own")
        }
        SetupChoice {
            objectName: "pictureOnline"
            text: Messages.i18n("Use an online service")
            hint: Messages.i18n("OpenAI, Google or OpenRouter with your key: no graphics card needed, but each picture costs money")
            symbol: "internet-services"
            accent: setup.accent
            nativeLook: setup.nativeLook
            onClicked: setup.choose("online")
        }
    }

    // Set it up for me: which model, then the setup's progress.
    ColumnLayout {
        objectName: "localForm"
        visible: setup.mode === "local" || setup.working || (setup.job.state === "failed" && setup.mode !== "own" && setup.mode !== "online")
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Messages.i18n("This computer has %1 (%2 GB for pictures). Choose the picture model; the recommended one suits it best.",
                       setup.sizeName(setup.info?.local?.size), setup.info?.local?.gpu_gib || 0)
        }
        QQC2.Label {
            objectName: "cpuWarning"
            visible: !!setup.info?.local?.warning
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Kirigami.Theme.neutralTextColor
            text: setup.info?.local?.warning || ""
        }
        Repeater {
            model: setup.localModels
            ThemedControls.RadioButton {
                required property var modelData
                objectName: "localModel-" + modelData.id
                Layout.fillWidth: true
                enabled: !setup.working && modelData.fits
                checked: setup.pickedModel === modelData.id
                text: setup.modelLine(modelData)
                onToggled: if (checked) setup.localModel = modelData.id
            }
        }
        QQC2.Label {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("Happy Bot keeps the generator itself up to date every week. New models appear here as suggestions; nothing large is downloaded without you choosing it.")
        }
        RowLayout {
            SetupButton {
                objectName: "startPictureSetup"
                accent: setup.accent
                nativeLook: setup.nativeLook
                primary: true
                icon.name: "download"
                text: setup.working ? Messages.i18n("Setting up…") : Messages.i18n("Set up")
                enabled: !setup.working && !setup.busy
                onClicked: setup.installLocal()
            }
            ThemedControls.Button {
                text: Messages.i18n("Back")
                visible: !setup.working
                onClicked: setup.mode = ""
            }
        }
        ThemedControls.ProgressBar {
            visible: setup.working
            Layout.fillWidth: true
            from: 0
            to: Math.max(1, setup.job.total || 0)
            value: Math.min(setup.job.completed || 0, to)
            indeterminate: !(setup.job.total > 0)
        }
        QQC2.Label {
            objectName: "pictureSetupProgress"
            visible: setup.working && !!setup.job.message
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: setup.job.message + (setup.job.total > 0 ? Messages.i18n(" (%1 of %2 GB)", (setup.job.completed / 1e9).toFixed(1), (setup.job.total / 1e9).toFixed(1)) : "")
        }
    }

    // Connect my own generator, or an online service.
    ColumnLayout {
        objectName: "serviceForm"
        visible: setup.mode === "own" || setup.mode === "online"
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        Kirigami.FormLayout {
            Layout.fillWidth: true
            AssistantComboBox {
                id: ownKind
                objectName: "ownKind"
                visible: setup.mode === "own"
                Kirigami.FormData.label: Messages.i18n("Kind:")
                nativeLook: setup.nativeLook
                accent: setup.accent
                model: setup.ownKinds.map(kind => kind.label)
                onActivated: setup.tested = false
            }
            AssistantComboBox {
                id: onlineKind
                objectName: "onlineKind"
                visible: setup.mode === "online"
                Kirigami.FormData.label: Messages.i18n("Service:")
                nativeLook: setup.nativeLook
                accent: setup.accent
                model: setup.onlineKinds.map(kind => kind.label)
                onActivated: setup.refreshDefaults()
            }
            ThemedControls.TextField {
                id: address
                objectName: "pictureAddress"
                visible: setup.mode === "own" || setup.current?.service === "other"
                Kirigami.FormData.label: Messages.i18n("Address:")
                Layout.fillWidth: true
                placeholderText: setup.mode === "own" ? (setup.current?.placeholder || "") : "https://api.example.com"
                onTextChanged: setup.tested = false
            }
            ThemedControls.PasswordField {
                id: key
                objectName: "pictureKey"
                Kirigami.FormData.label: setup.mode === "own" ? Messages.i18n("Key (if it needs one):") : Messages.i18n("API key:")
                Layout.fillWidth: true
                placeholderText: setup.info?.has_key && setup.info?.service === setup.service ? Messages.i18n("Saved") : ""
                onTextChanged: setup.tested = false
            }
            ThemedControls.TextField {
                id: modelField
                objectName: "pictureModel"
                Kirigami.FormData.label: Messages.i18n("Model:")
                Layout.fillWidth: true
                placeholderText: setup.mode === "own" ? Messages.i18n("Optional: the model or checkpoint to use") : ""
            }
            ThemedControls.TextField {
                id: price
                objectName: "picturePrice"
                visible: setup.mode === "online" && !setup.current?.reports
                Kirigami.FormData.label: Messages.i18n("Price per picture:")
                inputMethodHints: Qt.ImhFormattedNumbersOnly
                placeholderText: "0.04"
            }
            ThemedControls.TextField {
                id: cap
                objectName: "pictureCap"
                visible: setup.mode === "online"
                Kirigami.FormData.label: Messages.i18n("Monthly limit:")
                inputMethodHints: Qt.ImhFormattedNumbersOnly
                placeholderText: Messages.i18n("No limit")
                text: (setup.info?.monthly_cap || 0) > 0 ? String(setup.info.monthly_cap) : ""
            }
        }
        QQC2.Label {
            visible: setup.mode === "online"
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            font: Kirigami.Theme.smallFont
            opacity: 0.8
            text: Messages.i18n("Each picture costs money (usually a few cents) and what you describe goes to that company. Happy Bot shows what each picture cost and stops at your monthly limit. Local only turns online pictures off.")
        }
        RowLayout {
            spacing: Kirigami.Units.smallSpacing
            ThemedControls.Button {
                visible: setup.mode === "online" && !!setup.current?.keys
                text: Messages.i18n("Get a key")
                icon.name: "internet-web-browser"
                onClicked: Qt.openUrlExternally(setup.current.keys)
            }
            ThemedControls.Button {
                objectName: "pictureCheck"
                text: setup.busy ? Messages.i18n("Testing…") : Messages.i18n("Test")
                enabled: !setup.busy && (setup.mode === "online" && setup.current?.service !== "other" || address.text.trim().length > 0)
                onClicked: setup.check()
            }
            ThemedControls.Button {
                objectName: "pictureTestPicture"
                text: Messages.i18n("Make a test picture")
                enabled: setup.tested && !setup.busy
                onClicked: setup.testPicture()
            }
            SetupButton {
                objectName: "pictureUse"
                accent: setup.accent
                nativeLook: setup.nativeLook
                primary: true
                text: setup.mode === "own" ? Messages.i18n("Use this generator") : Messages.i18n("Use this service")
                enabled: setup.tested && !setup.busy
                onClicked: setup.save()
            }
        }
        QQC2.Label {
            visible: setup.tested
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Kirigami.Theme.positiveTextColor
            text: setup.testDetail ? Messages.i18n("It works (%1).", setup.testDetail) : Messages.i18n("It works.")
        }
        PicturesCard {
            visible: setup.sample.length > 0
            Layout.fillWidth: true
            pictures: setup.sample
            client: setup.page.client
            nativeLook: setup.nativeLook
            accent: setup.accent
        }
        RowLayout {
            ThemedControls.Switch {
                id: familySafe
                objectName: "familySafeChoice"
                checked: setup.info?.family_safe !== false
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("Family-safe pictures")
            }
        }
    }

    ClosableMessage {
        objectName: "pictureSetupProblem"
        Layout.fillWidth: true
        message: setup.problem || (setup.job.state === "failed" ? setup.job.message : "")
        type: Kirigami.MessageType.Error
        onDismissed: { setup.problem = ""; if (setup.job.state === "failed") setup.job = {state: "idle", message: ""}; }
    }
}
