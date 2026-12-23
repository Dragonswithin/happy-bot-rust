// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The setup wizard's card (ResultsView.qml shows it after the theme step):
 * a hub of features (`features`) and, for the chosen one, its own setup form
 * in a Loader: chat models (SetupModels.qml), voice typing (SetupVoice.qml),
 * read aloud (SetupReadAloud.qml), file search (RoleChooser.qml, with
 * answering from the user's documents below it: MeaningSearch.qml, `guided`),
 * web search (RoleChooser.qml, with the browser results Happy Bot shows below
 * it: BrowserResults.qml), the offline library (OfflineLibrarySetup.qml), photo
 * search (PhotoSetup.qml), image generation (PictureSetup.qml), office apps (OfficeSetup.qml) and
 * calendar & mail (PimSetup.qml) and Home Assistant (HomeSetup.qml). File
 * and web search each have "Turn off" once set up (`TurnOffRole`, `markOff`);
 * the Chat step also lists the user's models to reorder, test and remove.
 * Every form saves through its own DaemonSettings.qml store (`store`).
 * A step the system does not have yet (the session's `missing`) is left out.
 *
 * `configured` says which features are set up, from the saved settings plus
 * those finished in this visit (`completedHere`, through `markReady`).
 * On a feature's step, the step's own buttons ("Use this", "Use this Immich",
 * a finished download…) save and stay on the step, and the banner says it is
 * set up and that "Save" goes back (`markReady`; turning one off says so,
 * `markOff`); settings changed afterwards say "Saved.". "Save" at the bottom
 * (enabled once that feature is set up) is the one way back to the list; a
 * step with something of its own to finish first provides `saveStep()`,
 * which answers "saved" or "waiting" (File search, Read aloud). On the list, "Finish setup" is always shown and is enabled
 * once something is set up; it saves `first_run_skipped` when needed and
 * emits `finished`;
 * Back on the hub emits `returned`. Recommendations for chat and voice come
 * from `/setup/options` (`loadOptions`). `step` opens one feature directly
 * (Settings' Setup page, ConfigSetup.qml, through `happy-bot app setup --step`).
 *
 * The wizard is the only place these features are set up and managed:
 * Settings has no copy of them.
 */
QQC2.Control {
    id: wizard
    objectName: "firstRunStepCard"
    readonly property color accent: wizardAccent
    // The forms inside a step ask the shared preferences, which only Settings reads by itself.
    Binding { target: SharedUiPreferences; property: "missing"; value: wizard.session.missing; restoreMode: Binding.RestoreNone }
    required property color wizardAccent
    required property bool nativeLook
    required property var session
    signal finished()
    signal returned()

    property int feature: -1
    property int requestedFeature: -1
    // Without a storage step there are no save locations to choose first.
    readonly property bool storageComplete: store.settings?.ui?.storage_setup_complete === true
        || session.missing.includes("storage")
    readonly property string featureId: features[feature]?.id || ""
    readonly property bool needsOptions: featureId === "chat" || featureId === "voice"
    // A step to open, by its id in `features` (ResultsView.qml `openSetup` with a step, from Settings).
    property string step: ""
    onStepChanged: openStep()
    Component.onCompleted: openStep()
    function openStep() {
        if (!store.ready) return;
        const index = features.findIndex(item => item.id === step);
        if (index >= 0) openFeature(index);
    }
    property var options: null
    property bool refreshing: false
    property bool finishing: false
    property var completedHere: ({})
    property bool justConfigured: false
    property bool savePending: false  // Save asked the step to finish (search my documents) and waits
    readonly property var configured: Object.assign({
        chat: Object.keys(store.settings?.models || {}).length > 0,
        files: !!store.settings?.roles?.file_search || (store.settings?.semantic_search?.folders || []).length > 0,
        speech: store.settings?.voice?.speech_engine === "piper" && !!store.settings?.voice?.piper_model,
        web: !!store.settings?.roles?.web_search,
        library: session.libraryReady,
        photos: !!store.settings?.photos?.enabled,
        pictures: !!store.settings?.pictures?.enabled,
        office: !!store.settings?.office?.suite,
        pim: !!(store.settings?.pim?.dav?.url && store.settings?.pim?.dav?.user)
             || !!(store.settings?.pim?.mail?.imap_host && store.settings?.pim?.mail?.user),
        home: !!store.settings?.home?.url,  // saved only once Home Assistant accepted the token
        voice: !!store.settings?.voice?.enabled && !!(store.settings.voice.base_url || store.settings.voice.whisper_model)
    }, completedHere)
    readonly property bool featureReady: feature >= 0 && !!configured[features[feature].id]
    readonly property var features: [
        {id:"storage", page:storagePage, title:Messages.i18n("Storage"), icon:"drive-harddisk-symbolic",
         hint:storageComplete ? Messages.i18n("Review save locations") : Messages.i18n("Start here to choose save locations and unlock the other cards.")},
        {id:"chat", page:chat, title:Messages.i18n("Chat"), icon:"view-conversation-balloon-symbolic", hint:Messages.i18n("Ask Happy Bot a question")},
        {id:"voice", page:voice, title:Messages.i18n("Voice typing"), icon:"audio-input-microphone-symbolic", hint:Messages.i18n("Speak instead of typing")},
        {id:"speech", page:speech, title:Messages.i18n("Read aloud"), icon:"audio-speakers-symbolic", hint:Messages.i18n("Listen to replies")},
        {id:"files", page:files, title:Messages.i18n("File search"), icon:"edit-find-symbolic", hint:Messages.i18n("Find files on this computer")},
        {id:"web", page:web, title:Messages.i18n("Web search"), icon:"globe-symbolic", hint:Messages.i18n("Find answers online")},
        {id:"library", page:offlineLibrary, title:Messages.i18n("Offline library"), icon:"documentation-symbolic", hint:Messages.i18n("Read reference sites offline")},
        {id:"photos", page:photoSearch, title:Messages.i18n("Photo search"), icon:"camera-photo-symbolic", hint:Messages.i18n("Find photos by what, who, when or where")},
        {id:"pictures", page:pictureMaking, title:Messages.i18n("Image generation"), icon:"draw-brush-symbolic", hint:Messages.i18n("Make pictures from a description")},
        {id:"office", page:officeApps, title:Messages.i18n("Office apps"), icon:"document-new-symbolic", hint:Messages.i18n("Make documents, spreadsheets and presentations")},
        {id:"pim", page:calendarMail, title:Messages.i18n("Calendar & mail"), icon:"view-calendar", hint:Messages.i18n("Your own calendar, contacts and mail servers")},
        {id:"home", page:homeAssistant, title:Messages.i18n("Home Assistant"), icon:"go-home", hint:Messages.i18n("Lights, heating and sensors in your home")}
    ].filter(item => !session.missing.includes(item.id))
    readonly property string title: feature < 0 ? Messages.i18n("What would you like to set up?") : features[feature].title
    function loadOptions() {
        if (refreshing) return;
        refreshing = true;
        session.request("GET", "/setup/options", null,
            data => {
                wizard.options = data;
                if (data.catalog_due && !store.settings?.agent?.local_only) {
                    wizard.session.request("POST", "/setup/options/refresh", {force:false},
                        updated => { wizard.options = updated; wizard.refreshing = false; },
                        () => { wizard.options = data; wizard.refreshing = false; });
                } else {
                    wizard.refreshing = false;
                }
            },
            data => {
                wizard.refreshing = false;
                store.report(data.error || Messages.i18n("Could not load setup recommendations."), true);
            });
    }
    function openFeature(index) {
        store.report("", false);
        savePending = false;
        justConfigured = false;
        if (index >= 0 && !storageComplete && features[index].id !== "storage") {
            requestedFeature = index;
            feature = features.findIndex(item => item.id === "storage");
            return;
        }
        requestedFeature = -1;
        feature = index;
        if (needsOptions) loadOptions();
    }
    // A feature turned off on its step: the list no longer counts it as set up.
    function markOff(id) {
        const changed = Object.assign({}, completedHere);
        delete changed[id];
        completedHere = changed;
        const turned = features.find(item => item.id === id);
        store.report(Messages.i18n("%1 is turned off.", turned ? turned.title : id), false);
    }
    // Every step's own buttons save and stay (the user may change more here); the banner says so the same
    // way on every step, keeping a step's own success message ("File search is set up with …") when it
    // gave one. Only the Save button at the bottom goes back to the list.
    function markReady() {
        justConfigured = true;
        completedHere = Object.assign({}, completedHere, {[features[feature].id]:true});
        const hint = Messages.i18n("Press Save to go back to the list, or change more here.");
        if (store.message.indexOf(hint) >= 0) return;
        const head = !store.message || store.messageIsError || store.message === Messages.i18n("Saved.")
            ? Messages.i18n("%1 is set up.", features[feature].title) : store.message;
        store.report(head + " " + hint, false);
    }
    function back() {
        if (feature === -1) returned();
        else if (body.item?.goBack && body.item.goBack()) return;
        else openFeature(-1);
    }
    function finish() {
        if (session.ui.first_run_skipped === true) {
            finished();
            return;
        }
        finishing = true;
        session.request("POST", "/ui", {changes:{first_run_skipped:true}}, data => {
            wizard.session.ui = data.ui;
            wizard.finished();
        }, data => {
            wizard.finishing = false;
            store.report(data.error || Messages.i18n("Could not finish setup. Try again."), true);
        });
    }
    padding: Kirigami.Units.largeSpacing * 1.5
    leftPadding: padding
    rightPadding: padding
    topPadding: padding
    bottomPadding: padding
    background: Rectangle {
        radius: Kirigami.Units.cornerRadius * 2
        border.color: Qt.alpha(wizard.wizardAccent, 0.38)
        gradient: Gradient {
            GradientStop { position: 0; color: Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(wizard.wizardAccent, wizard.nativeLook ? 0.08 : 0.33)) }
            GradientStop { position: 1; color: Qt.tint(Kirigami.Theme.backgroundColor, Qt.alpha(wizard.wizardAccent, wizard.nativeLook ? 0 : 0.09)) }
        }
    }
    contentItem: ColumnLayout {
        spacing: Kirigami.Units.largeSpacing
        RowLayout {
            Layout.fillWidth: true
            Kirigami.Heading {
                Layout.fillWidth: true
                level: 2
                font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.45
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
                text: wizard.title
            }
            GreetingPortrait {
                Layout.preferredWidth: Kirigami.Units.gridUnit * 3
                Layout.preferredHeight: Layout.preferredWidth
                robotStyle: wizard.session.ui.robot_style || "pip"
                iconSource: Look.assistantIcon(!wizard.nativeLook, robotStyle)
                accent: wizard.wizardAccent
                animate: !wizard.nativeLook && wizard.session.ui.mascot_animations !== false
            }
        }
        QQC2.ScrollView {
            id: scroll
            Layout.fillWidth: true
            Layout.fillHeight: true
            contentWidth: availableWidth
            clip: true
            QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff
            ColumnLayout {
                width: scroll.availableWidth
                spacing: Kirigami.Units.largeSpacing
                DaemonSettings { id: store; Layout.fillWidth: true; client: wizard.session; onReadyChanged: if (ready) wizard.openStep() }
                QQC2.Label {
                    visible: wizard.needsOptions && wizard.refreshing && !wizard.options
                    text: Messages.i18n("Checking this computer’s memory, processor and disk space…")
                }
                Loader {
                    id: body
                    Layout.fillWidth: true
                    active: store.ready
                    sourceComponent: wizard.features[wizard.feature]?.page || hub
                    onLoaded: scroll.contentItem.contentY = 0
                }
                ThemedControls.Button {
                    visible: wizard.needsOptions && !wizard.options && !wizard.refreshing
                    text: Messages.i18n("Retry recommendations")
                    onClicked: wizard.loadOptions()
                }
            }
        }
        RowLayout {
            Layout.fillWidth: true
            SetupButton {
                accent: wizard.wizardAccent
                nativeLook: wizard.nativeLook
                objectName: "firstRunBack"
                icon.name: "go-previous"
                text: Messages.i18n("Back")
                enabled: !body.item?.setupBusy && !wizard.finishing && !wizard.savePending
                onClicked: wizard.back()
            }
            Item { Layout.fillWidth: true }
            // On a feature's step: Save returns to the list of features once that feature is set up.
            SetupButton {
                accent: wizard.wizardAccent
                nativeLook: wizard.nativeLook
                primary: true
                objectName: "saveSetupStep"
                visible: wizard.feature >= 0
                // A step with something of its own to save (File search: document folders switched on
                // but not indexed yet, `canSave`) can be saved before it counts as set up.
                enabled: (wizard.featureReady || !!body.item?.canSave) && !body.item?.setupBusy && !wizard.savePending
                text: wizard.savePending ? Messages.i18n("Saving…") : Messages.i18n("Save")
                icon.name: "document-save"
                onClicked: {
                    // `saveStep` is the wizard's own hook (a step's other functions named save are its own).
                    const result = body.item?.saveStep ? body.item.saveStep() : "saved";
                    if (result === "waiting") wizard.savePending = true;
                    else if (result === "saved" && wizard.featureReady) wizard.openFeature(-1);
                }
            }
            // On the list of features: always there, greyed out until something is set up.
            SetupButton {
                accent: wizard.wizardAccent
                nativeLook: wizard.nativeLook
                primary: true
                objectName: "finishFirstRunSetup"
                visible: wizard.feature === -1
                enabled: wizard.storageComplete && !wizard.finishing && !body.item?.setupBusy
                    && (wizard.session.ui.first_run_skipped === true || Object.values(wizard.configured).some(Boolean))
                text: Messages.i18n("Finish setup")
                icon.name: "dialog-ok"
                onClicked: wizard.finish()
            }
        }
    }
    Component {
        id: storagePage
        ColumnLayout {
            id: locations
            readonly property var choices: [
                {id:"models", title:Messages.i18n("Local chat downloads")},
                {id:"archives", title:Messages.i18n("Offline library archives")},
                {id:"pictures", page:pictureMaking, title:Messages.i18n("Image generation downloads")},
                {id:"generated", title:Messages.i18n("Generated pictures and editing sessions")},
                {id:"history", title:Messages.i18n("Conversation history")},
                {id:"voices", title:Messages.i18n("Read-aloud voices")},
                {id:"speech", page:speech, title:Messages.i18n("Dictation and wake-word files")},
                {id:"search", title:Messages.i18n("Document search files and index")},
                {id:"photo_index", title:Messages.i18n("Photo index and place names")},
                {id:"photo_service", title:Messages.i18n("Immich photo library and database")},
                {id:"calendar", title:Messages.i18n("Calendars and contacts")},
                {id:"home", page:homeAssistant, title:Messages.i18n("Home Assistant data")},
                {id:"web", page:web, title:Messages.i18n("Web search service")},
                {id:"software", title:Messages.i18n("Feature runtimes, Python and installation cache")},
                {id:"accounting", title:Messages.i18n("AI usage and spending history")},
                {id:"backups", title:Messages.i18n("Setup backups")},
                {id:"settings", title:Messages.i18n("Private settings and credentials")},
                {id:"session", title:Messages.i18n("Temporary session files")}
            ]
            property var folder: null
            readonly property bool setupBusy: !!folder?.moving || !!folder?.changing
            readonly property bool canSave: !!folder?.info && !setupBusy && !folder.pending
                && !locationRows.itemAt(0)?.item?.checkingDrives
            function saveStep() {
                if (wizard.storageComplete) {
                    wizard.openFeature(-1);
                    return "saved";
                }
                wizard.session.request("POST", "/ui", {changes:{storage_setup_complete:true}}, data => {
                    wizard.session.ui = data.ui;
                    store.settings = Object.assign({}, store.settings, {ui:data.ui});
                    wizard.openFeature(wizard.requestedFeature);
                }, data => {
                    wizard.savePending = false;
                    store.report(data.error || Messages.i18n("Could not save storage setup. Try again."), true);
                });
                return "waiting";
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("Choose where to save each type of file. You can keep the recommended defaults or use different drives.")
            }
            AssistantComboBox {
                id: locationPicker
                objectName: "storageCategory"
                Layout.fillWidth: true
                Accessible.name: Messages.i18n("Storage location to change")
                accent: wizard.wizardAccent
                nativeLook: wizard.nativeLook
                enabled: !locations.setupBusy && !locations.folder?.pending
                model: locations.choices.map(item => item.title)
                currentIndex: 0
                onCurrentIndexChanged: locations.folder = locationRows.itemAt(currentIndex)?.item ?? null
            }
            Repeater {
                id: locationRows
                model: locations.choices
                Loader {
                    required property var modelData
                    required property int index
                    id: locationRow
                    onLoaded: if (index === locationPicker.currentIndex) locations.folder = item
                    active: index === 0 || index === locationPicker.currentIndex
                    visible: index === locationPicker.currentIndex
                    Layout.fillWidth: true
                    sourceComponent: DownloadFolder {
                        kind: locationRow.modelData.id
                        recommendSsd: kind === "models"
                        page: store
                        accent: wizard.wizardAccent
                        nativeLook: wizard.nativeLook
                    }
                }
            }
            ThemedControls.Button {
                visible: !locations.folder?.info && !!locations.folder?.failure
                text: Messages.i18n("Retry")
                onClicked: locations.folder.refresh()
            }
        }
    }
    Component {
        id: hub
        GridLayout {
            columns: width >= Kirigami.Units.gridUnit * 22 ? 2 : 1
            uniformCellWidths: true
            rowSpacing: Kirigami.Units.largeSpacing
            columnSpacing: rowSpacing
            Repeater {
                model: wizard.features
                SetupChoice {
                    required property int index
                    required property var modelData
                    objectName: "setupChoice-" + modelData.id
                    Layout.fillHeight: true
                    enabled: modelData.id === "storage" || wizard.storageComplete
                    accent: wizard.wizardAccent
                    nativeLook: wizard.nativeLook
                    text: modelData.title
                    hint: modelData.id === "chat" && Object.keys(store.settings?.models || {}).length
                        ? Object.entries(store.settings.models).map(([name, entry]) => entry.model || name).join(" · ")
                        : wizard.configured[modelData.id] ? Messages.i18n("Set up") : modelData.hint
                    symbol: !enabled ? "object-locked"
                        : (modelData.id === "storage" ? wizard.storageComplete : wizard.configured[modelData.id])
                            ? "dialog-ok" : modelData.icon
                    onClicked: wizard.openFeature(index)
                }
            }
        }
    }
    Component {
        id: chat
        SetupModels {
            simpleSetup: true
            onChatCleared: { wizard.justConfigured = false; wizard.markOff("chat"); }
            page: store
            guided: true
            options: wizard.options
            onConfigured: wizard.markReady()
            onOptionsStale: wizard.loadOptions()
        }
    }
    Component {
        id: voice
        SetupVoice {
            page: store
            embedded: true
            options: wizard.options
            onConfigured: wizard.markReady()
            onRefreshRequested: wizard.loadOptions()
        }
    }
    Component {
        id: speech
        // A voice set up here finishes the step; Save also accepts a system voice that can speak.
        SetupReadAloud {
            id: reader
            embedded: true
            page: store
            onVoiceReady: wizard.markReady()
            readonly property bool canSave: reader.ready
            function saveStep() {
                if (reader.ready) wizard.markReady();
                return "saved";
            }
        }
    }
    // Finding files by name, then (optional) answering from the user's documents: one step.
    Component {
        id: files
        ColumnLayout {
            readonly property bool setupBusy: fileChooser.setupBusy
            readonly property bool canSave: documentsForm.active
            function saveStep() { return documentsForm.save(); }
            spacing: Kirigami.Units.largeSpacing
            RoleChooser {
                id: fileChooser
                Layout.fillWidth: true
                page: store
                guided: true
                role: "file_search"
                onDone: wizard.markReady()
            }
            TurnOffRole {
                role: "file_search"
                text: Messages.i18n("Turn off file search")
                onTurnedOff: wizard.markOff("files")
            }
            MeaningSearch {
                id: documentsForm
                objectName: "documentsSetup"
                Layout.fillWidth: true
                Layout.topMargin: Kirigami.Units.largeSpacing
                page: store
                guided: true
                nativeLook: wizard.nativeLook
                accent: wizard.wizardAccent
                onStarted: {
                    wizard.markReady();
                    if (wizard.savePending) wizard.openFeature(-1);
                }
                onNoticeChanged: if (notice) wizard.savePending = false  // the request failed: stay here
            }
        }
    }
    // Web search, then which browser results Happy Bot shows (BrowserResults.qml).
    Component {
        id: web
        ColumnLayout {
            readonly property bool setupBusy: webChooser.setupBusy
            spacing: Kirigami.Units.largeSpacing
            RoleChooser {
                id: webChooser
                Layout.fillWidth: true
                page: store
                guided: true
                role: "web_search"
                onDone: wizard.markReady()
            }
            TurnOffRole {
                role: "web_search"
                text: Messages.i18n("Turn off web search")
                onTurnedOff: wizard.markOff("web")
            }
            BrowserResults {
                objectName: "wizardBrowserResults"
                visible: !wizard.session.missing.includes("bookmarks")
                Layout.fillWidth: true
                Layout.topMargin: Kirigami.Units.largeSpacing
                page: store
                nativeLook: wizard.nativeLook
                accent: wizard.wizardAccent
            }
        }
    }
    // "Turn off" for a search role that is set up: its tool stops being used; the tool itself stays.
    component TurnOffRole: ThemedControls.Button {
        required property string role
        signal turnedOff()
        objectName: "turnOff-" + role
        visible: !!store.settings?.roles?.[role]
        icon.name: "edit-delete-remove"
        onClicked: store.save(settings => { delete settings.roles[role]; }, () => turnedOff())
    }
    Component {
        id: photoSearch
        PhotoSetup {
            page: store
            nativeLook: wizard.nativeLook
            accent: wizard.wizardAccent
            onConfigured: { wizard.markReady(); wizard.session.refreshStatus(); }
            onTurnedOff: { wizard.markOff("photos"); wizard.session.refreshStatus(); }
        }
    }
    Component {
        id: pictureMaking
        PictureSetup {
            page: store
            nativeLook: wizard.nativeLook
            accent: wizard.wizardAccent
            onConfigured: { wizard.markReady(); wizard.session.refreshStatus(); }
            onTurnedOff: { wizard.markOff("pictures"); wizard.session.refreshStatus(); }
        }
    }
    Component {
        id: calendarMail
        PimSetup {
            page: store
            nativeLook: wizard.nativeLook
            accent: wizard.wizardAccent
            onConfigured: { wizard.markReady(); wizard.session.refreshStatus(); }
            onTurnedOff: { wizard.markOff("pim"); wizard.session.refreshStatus(); }
        }
    }
    Component {
        id: homeAssistant
        HomeSetup {
            page: store
            nativeLook: wizard.nativeLook
            accent: wizard.wizardAccent
            onConfigured: { wizard.markReady(); wizard.session.refreshStatus(); }
            onTurnedOff: { wizard.markOff("home"); wizard.session.refreshStatus(); }
        }
    }
    Component {
        id: officeApps
        OfficeSetup {
            page: store
            nativeLook: wizard.nativeLook
            accent: wizard.wizardAccent
            onConfigured: { wizard.markReady(); wizard.session.refreshStatus(); }
            onTurnedOff: { wizard.markOff("office"); wizard.session.refreshStatus(); }
        }
    }
    Component {
        id: offlineLibrary
        OfflineLibrarySetup {
            page: store
            guided: true
            onLibraryReady: { wizard.markReady(); wizard.session.refreshStatus(); }
        }
    }
}
