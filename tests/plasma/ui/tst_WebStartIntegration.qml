// SPDX-License-Identifier: MIT
import QtQuick
import QtCore
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 800
    height: 700
    function i18n(text, ...values) {
        return text.replace(/%(\d+)/g, (match, number) => values[number - 1] ?? match);
    }
    function i18np(one, many, count) { return count === 1 ? one : many; }
    function i18nc(context, text) { return text; }

    HappyBot.ResultsView {
        id: view
        useRobotMascot: session.ui.robot_mascot
        session: HappyBot.AssistantSession {
            id: session
            property var requests: []
            function request(method, path, body, success, failure) {
                requests.push({ method, path, body, success, failure });
            }
        }
        onHitActivated: location => session.openLocation(location)
    }
    SignalSpy { id: edits; target: view; signalName: "queryEdited" }
    TextEdit { id: pastedReply; visible: false; textFormat: TextEdit.PlainText }

    TestCase {
        name: "WebStartIntegration"
        when: windowShown
        readonly property var site: ({ host: "example.org", location: "https://example.org/", title: "Example", pinned: false })
        readonly property string query: "keyboard shortcuts"

        function findVisible(item, predicate) {
            if (!item.visible) return null;
            if (predicate(item)) return item;
            for (const child of item.children) {
                const match = findVisible(child, predicate);
                if (match) return match;
            }
            return null;
        }
        function requestsAt(path) { return session.requests.filter(req => req.path === path); }
        function settingsRead() {
            let request = latest("/settings");
            if (request.answered) {
                findChild(view, "settingsMessage").parent.reload();
                request = latest("/settings");
            }
            compare(request.method, "GET");
            verify(!request.answered);
            request.answered = true;
            return request;
        }
        function latest(path) {
            const found = requestsAt(path);
            verify(found.length > 0, "Expected a request for " + path);
            return found[found.length - 1];
        }
        function test_wrapped_chat_reply_rendering_and_read_aloud() {
            const saved = session.ui;
            const spoken = () => findVisible(view, item => item.text === "Read aloud" && !!item.clicked);
            const editorFor = text => findVisible(view, item => item instanceof TextEdit && item.readOnly
                                                  && item.getText(0, item.length).includes(text));
            try {
                session.stopFinding();
                session.newChat();
                session.ui = Object.assign({}, saved, {robot_mascot:true, robot_style:"orbit"});
                session.applyEvent({type:"user", text:"Remove the package."});
                session.applyEvent({type:"text_delta", text:"Package removed.\n\n<response>\nTwo dependencies"});
                tryVerify(() => !!editorFor("Two dependencies"));
                session.applyEvent({type:"text_delta", text:" remain.\n</response>"});
                const reply = editorFor("Two dependencies");
                verify(!!reply);
                verify(reply.getText(0, reply.length).replace(/\u2029/g, "\n").match(/removed\.\s+Two dependencies remain\./));
                verify(!view.nativeLook && view.robotStyle === "orbit");
                const copy = findVisible(view, item => item.text === "Copy answer" && !!item.clicked);
                verify(!!copy);
                copy.clicked();
                pastedReply.clear();
                pastedReply.paste();
                verify(/Package removed\.\s+Two dependencies remain\./.test(pastedReply.text));
                verify(!pastedReply.text.includes("<response>"));
                verify(!!spoken());
                spoken().clicked();
                compare(latest("/speech/read").body.text, "Package removed.\n\nTwo dependencies remain.");
                latest("/speech/read").failure({error:"Speech test finished"});

                // Switch themes with this reply open, then exercise the same button again.
                session.ui = Object.assign({}, session.ui, {robot_mascot:false});
                verify(view.nativeLook);
                spoken().clicked();
                compare(latest("/speech/read").body.text, "Package removed.\n\nTwo dependencies remain.");
                latest("/speech/read").failure({error:"Speech test finished"});
                session.applyEvent({type:"user", text:"Return literal XML with a response element."});
                const xml = "<response>\nThe result is ready.\n</response>";
                session.applyEvent({type:"text_delta", text:xml});
                tryVerify(() => !!editorFor(xml));
                const reader = findVisible(view, item => item.objectName === "replyReader" && item.passage === xml);
                verify(!!reader);
                const readXml = findVisible(reader, item => item.text === "Read aloud" && !!item.clicked);
                verify(!!readXml);
                readXml.clicked();
                compare(latest("/speech/read").body.text, xml);
                latest("/speech/read").failure({error:"Speech test finished"});
            } finally {
                session.entries.clear();
                session.ui = saved;
            }
        }
        function test_first_run_opens_inline_setup_data() {
            return [{tag:"Pip", style:"pip", mascot:true}, {tag:"Orbit", style:"orbit", mascot:true},
                    {tag:"Native", style:"pip", mascot:false}];
        }
        function test_first_run_opens_inline_setup(theme) {
            session.stopFinding();
            session.needsSetup = true;
            session.uiLoaded = true;
            session.ui = Object.assign({}, session.ui, {storage_setup_complete:false, first_run_skipped:false, robot_style:theme.style, robot_mascot:theme.mascot});
            const start = findChild(view, "startFirstRunSetup");
            verify(start.visible);
            compare(start.text, "Next");
            const field = findChild(view, "assistantSearchField");
            verify(!field.visible);
            const welcome = findChild(view, "assistantWelcome");
            compare(welcome.buttons, []);
            // No empty tile row below the theme step, so the welcome does not scroll to blank space.
            verify(!findChild(view, "welcomeShortcuts").visible);
            const startRow = start.parent;
            tryVerify(() => Math.abs(welcome.implicitHeight - (startRow.y + startRow.height)) < 1);
            verify(!findChild(view, "skipFirstRunSetup"));
            start.clicked();
            verify(view.firstRunWizardOpen);
            const stepCard = findChild(view, "firstRunStepCard");
            compare(stepCard.title, "What would you like to set up?");
            verify(!field.visible);
            verify(!view.chatNavigationVisible);
            const settings = {agent:{}, ui:session.ui, models:{}, voice:{}, roles:{}};
            settingsRead().success({settings});
            const back = findChild(view, "firstRunBack");
            const storageCard = findChild(view, "setupChoice-storage");
            verify(storageCard.enabled && !findChild(view, "setupChoice-chat").enabled);
            compare(requestsAt("/storage/ssds").length, 0);
            storageCard.forceActiveFocus();
            keyClick(Qt.Key_Space);
            compare(stepCard.title, "Storage");
            back.clicked();
            verify(!findChild(view, "setupChoice-library").enabled);
            findChild(view, "setupChoice-storage").clicked();
            const storageSave = findChild(view, "saveSetupStep");
            const storage = {folder:"/test/ssd", free:200e9, used_bytes:10e9, move:{state:"idle"}};
            latest("/storage?kind=models").success(storage);
            compare(latest("/storage/ssds").body, {});
            verify(findChild(view, "chatDownloadSpaceEstimate").visible);
            verify(!findChild(view, "driveCheckModel"));
            latest("/storage/ssds").success({drives:[{name:"Drive A",mount:"/current",folder:"",current:true,recommended:true,mbps:280},
                {name:"Drive B",mount:"/home",folder:"/fast",mbps:200}]});
            verify(!findVisible(view, item => item.text === "Select Drive A"));
            const selectDrive = findVisible(view, item => item.text === "Select Drive B");
            selectDrive.forceActiveFocus();
            keyClick(Qt.Key_Space);
            compare(latest("/storage/check").body.folder, "/fast");
            latest("/storage/check").success({ok:true,folder:"/fast",free:300e9});
            verify(findVisible(view, item => item.text === "Selected drive: Drive B"));
            findVisible(findChild(view,"downloadFolderConfirm"), item => item.text === "Cancel").clicked();
            findChild(view, "storageCategory").currentIndex = 1;
            latest("/storage?kind=archives").success(storage);
            verify(findVisible(view, item => item.objectName === "downloadFolderLine").text.includes("/test/ssd"));
            findVisible(view, item => item.objectName === "defaultDownloadFolder").clicked();
            verify(!storageSave.enabled);
            latest("/storage/check").success({ok:true, folder:"", free:200e9});
            session.ui = Object.assign({}, session.ui, {robot_mascot:!theme.mascot});
            const confirmFolder = findVisible(view, item => item.objectName === "useDownloadFolder");
            verify(confirmFolder.visible && !storageSave.enabled);
            compare(confirmFolder.nativeLook, theme.mascot);
            confirmFolder.clicked();
            compare(latest("/storage").body.kind, "archives");
            latest("/storage").success({move:{state:"moving"}});
            verify(!storageSave.enabled);
            tryVerify(() => requestsAt("/storage?kind=archives").length > 1, 2500);
            latest("/storage?kind=archives").success(Object.assign({}, storage, {folder:"", default_folder:"/test/home", move:{state:"done"}}));
            settingsRead().success({settings});
            session.ui = settings.ui;
            const categories = findChild(view, "storageCategory");
            categories.currentIndex = categories.model.indexOf("Conversation history");
            latest("/storage?kind=history").success({folder:"", paths:["/example/history"], recommended_paths:["/example/history"], on_startup:true});
            verify(findVisible(view, item => item.objectName === "changeDownloadFolder"));
            categories.currentIndex = categories.model.indexOf("Private settings and credentials");
            latest("/storage?kind=settings").success({readonly:true,paths:["/example/config"],recommended_paths:["/example/config"]});
            verify(!findVisible(view, item => item.objectName === "changeDownloadFolder"));
            verify(findVisible(view, item => item.text === "/example/config"));
            verify(storageSave.enabled);
            storageSave.clicked();
            compare(latest("/ui").body.changes, {storage_setup_complete:true});
            latest("/ui").failure({error:"Try again"});
            compare(stepCard.title, "Storage");
            verify(storageSave.enabled);
            storageSave.clicked();
            settings.ui = Object.assign({}, settings.ui, {storage_setup_complete:true});
            latest("/ui").success({ui:settings.ui});
            verify(findChild(view, "setupChoice-chat").enabled);
            compare(stepCard.title, "What would you like to set up?");
            const finish = findChild(view, "finishFirstRunSetup");
            verify(finish.visible && !finish.enabled);  // always there, greyed out until something is set up
            function choose(id) { findChild(view, "setupChoice-" + id).clicked(); }
            choose("pim");
            latest("/pim").success({dav:{ready:false}, mail:{ready:false}, radicale:{set_up:false}});
            findChild(view, "mailChange").clicked();
            const mailAccess = findChild(view, "readOnlyMail");
            verify(mailAccess.visible && mailAccess.checked);
            compare(mailAccess.nativeLook, !theme.mascot);
            verify(!findChild(view, "smtpHost").visible);
            back.clicked();
            choose("library");
            latest("/library").success({set_up:false, archives:[], books:[], missing:[], download:{state:"idle"}});
            back.clicked();
            // File search: the file sources, with Search my documents below in the same step. The Documents
            // folder is suggested, and starting the index finishes the step.
            choose("files");
            compare(stepCard.title, "File search");
            verify(!findChild(view, "setupChoice-documents"));
            latest("/search/choices").success({choices:[{id:"builtin:folders", kind:"builtin", title:"Simple file name search",
                detail:"Nothing to install.", privacy:"", ready:true, problem:"", inputs:[], recommended:true}]});
            latest("/search/meaning/setup").success({folders:[], model:"", recommended:"potion-base-2M", phase:"idle",
                choices:[{id:"potion-base-2M", size:8.2, installed:false}, {id:"potion-base-8M", size:30.9, installed:false}]});
            const documents = findChild(view, "documentsSetup");
            verify(documents.visible);
            compare(documents.nativeLook, !theme.mascot);
            compare(documents.accent, view.accent);
            compare(documents.folders.length, 1);
            // The whole home folder is suggested; indexing skips what is not the user's to search.
            compare(documents.folders[0], decodeURIComponent(String(StandardPaths.writableLocation(StandardPaths.HomeLocation))
                                                            .replace(/^file:\/\//, "")));
            // Off for a new user: the options are there but greyed out until the switch is turned on.
            const documentsSwitch = findChild(view, "documentsSwitch");
            const documentsOptions = findChild(view, "documentsOptions");
            verify(documentsSwitch.visible && !documentsSwitch.checked && !documentsOptions.enabled);
            const index = findChild(view, "indexDocuments");
            verify(index.visible && !index.enabled);
            compare(findChild(view, "documentsDetail").model, ["Low detail · 8 MB · Recommended", "High detail · 31 MB"]);
            function labelled(item, start) {
                if (String(item.text || "").startsWith(start)) return true;
                for (const child of item.children) if (labelled(child, start)) return true;
                return false;
            }
            verify(!labelled(documents, "Refresh"));  // the catalog refresh button is gone
            const saveStep = findChild(view, "saveSetupStep");
            verify(saveStep.visible && !saveStep.enabled && !finish.visible);  // nothing set up on this step yet
            compare(back.text, "Back");
            documentsSwitch.click();
            verify(documentsSwitch.checked && documentsOptions.enabled && index.enabled);
            // How documents are read: defaults, then sliders moved to other steps.
            compare(findChild(view, "documentsFileSizeValue").text, "No limit");
            compare(findChild(view, "documentsTextValue").text, "About " + (2500).toLocaleString(Qt.locale(), "f", 0) + " pages");
            verify(findChild(view, "documentsOcr").checked);
            const sizeSlider = findChild(view, "documentsFileSize");
            compare(sizeSlider.value, sizeSlider.to);  // No limit sits fully to the right
            compare(findChild(view, "documentsTextLimit").value, 6);  // about 2,500 pages
            verify(!sizeSlider.wheelEnabled && !findChild(view, "documentsTextLimit").wheelEnabled);
            sizeSlider.value = 3;
            sizeSlider.moved();
            compare(findChild(view, "documentsFileSizeValue").text, "100 MB");
            const textSlider = findChild(view, "documentsTextLimit");
            textSlider.value = 2;
            textSlider.moved();
            compare(findChild(view, "documentsTextValue").text, "About 100 pages");
            findChild(view, "documentsOcr").click();
            verify(!documents.ocr);
            // Switched on without a folder, Save says so and stays.
            const suggested = documents.folders;
            documents.folders = [];
            saveStep.clicked();
            compare(stepCard.title, "File search");
            compare(documents.notice, "Choose a folder of documents, or turn Search my documents off.");
            documents.folders = suggested;
            // A refused folder: a red message under the switch, still on the step, the switch still on.
            saveStep.clicked();
            const refused = latest("/search/meaning/setup");
            compare(refused.body.action, "index");
            refused.failure({error:"Choose a folder inside your home folder, such as Documents, not the whole home folder."});
            const refusal = findChild(view, "documentsNotice");
            verify(refusal.visible);
            compare(refusal.type, 3);  // Kirigami.MessageType.Error
            compare(stepCard.title, "File search");
            verify(documentsSwitch.checked && saveStep.enabled);
            // Switching on and pressing Save is enough: Save starts indexing the chosen folders, then returns.
            saveStep.clicked();
            const started = latest("/search/meaning/setup");
            compare(started.body.action, "index");
            compare(started.body.model, "potion-base-2M");
            compare(started.body.folders, suggested);
            compare([started.body.ocr, started.body.max_file_mb, started.body.max_chars], [false, 100, 200000]);
            compare(saveStep.text, "Saving…");
            started.success({folders:suggested, model:"potion-base-2M", phase:"preparing", indexed:0, choices:[]});
            compare(stepCard.title, "What would you like to set up?");
            verify(finish.visible && !saveStep.visible);
            compare(findChild(view, "setupChoice-files").hint, "Set up");
            // Back in, the switch is still on: the daemon saved the choice when indexing started.
            choose("files");
            latest("/search/choices").success({choices:[{id:"builtin:folders", kind:"builtin", title:"Simple file name search",
                detail:"Nothing to install.", privacy:"", ready:true, problem:"", inputs:[], recommended:true}]});
            latest("/search/meaning/setup").success({folders:suggested, model:"potion-base-2M", phase:"indexing", indexed:1,
                max_file_mb:500, max_chars:200000,
                recommended:"potion-base-2M", choices:[{id:"potion-base-2M", size:8.2, installed:true}]});
            const reopened = findChild(view, "documentsSwitch");
            // The sliders show what was saved, at the right step.
            compare(findChild(view, "documentsFileSize").value, 5);  // 500 MB
            compare(findChild(view, "documentsFileSizeValue").text, "500 MB");
            compare(findChild(view, "documentsTextLimit").value, 2);  // about 100 pages
            verify(reopened.checked && findChild(view, "documentsOptions").enabled);
            // Turning it off while indexing pauses first, then deletes the index once the pause has taken.
            reopened.click();
            verify(!findChild(view, "documentsOptions").enabled);
            const pause = latest("/search/meaning/setup");
            compare(pause.body.action, "pause");
            pause.success({folders:suggested, model:"potion-base-2M", phase:"paused", indexed:1, choices:[]});
            const clear = latest("/search/meaning/setup");
            compare(clear.body.action, "clear");
            clear.success({folders:[], model:"", recommended:"potion-base-2M", phase:"idle", indexed:0, choices:[]});
            verify(!reopened.checked);
            verify(saveStep.enabled);  // File search was set up in this visit
            saveStep.clicked();
            compare(stepCard.title, "What would you like to set up?");
            compare(findChild(view, "setupChoice-files").hint, "Set up");
            // A step's own button saves and stays, with the same banner on every step; only Save goes back.
            choose("photos");
            compare(stepCard.title, "Photo search");
            const photoStep = findChild(view, "photoChoices").parent;
            photoStep.configured();  // what "Use this Immich" or "Search these folders" signals once saved
            compare(stepCard.title, "Photo search");  // still on the step
            compare(findChild(view, "settingsMessage").message,
                    "Photo search is set up. Press Save to go back to the list, or change more here.");
            const photoSave = findChild(view, "saveSetupStep");
            verify(photoSave.enabled);
            photoSave.clicked();
            compare(stepCard.title, "What would you like to set up?");
            choose("photos");
            findChild(view, "photoChoices").parent.turnedOff();
            compare(findChild(view, "settingsMessage").message, "Photo search is turned off.");
            back.clicked();
            choose("voice");
            latest("/setup/options").success({speech_model:"base"});
            verify(!findChild(view, "prepareDictation").visible);
            back.clicked();
            choose("speech");
            compare(stepCard.title, "Read aloud");
            const speechSave = findChild(view, "saveSetupStep");
            verify(speechSave.visible && !speechSave.enabled);
            // The system voice without a synthesizer says why; the recommended setup is first.
            latest("/speech/voices").success({ready:false, voices:[], problem:"The system voice has nothing to speak with."});
            verify(findChild(view, "systemVoiceProblem").visible);
            // No engine drop-down: the system voice is a checkbox, greyed out while it cannot speak.
            const systemVoice = findChild(view, "useSystemVoice");
            verify(systemVoice.visible && !systemVoice.enabled && !systemVoice.checked);
            // Changing a voice setting inside the wizard really saves it (the step's own save is not the wizard's).
            systemVoice.checked = true;
            systemVoice.toggled();
            const systemSaved = latest("/settings");
            compare([systemSaved.method, systemSaved.body.settings.voice.speech_engine], ["PUT", "dispatcher"]);
            systemSaved.success({settings});
            systemVoice.checked = false;
            // Other voices open on request: the list loads at once, in the user's language, each voice with
            // who it is, where it is from, its quality and size; Listen plays its sample, Use downloads and saves it.
            const piperOptions = findChild(view, "piperOptions");
            verify(!piperOptions.visible);
            findChild(view, "otherVoices").clicked();
            verify(piperOptions.visible);
            verify(latest("/speech/catalog?locale=" + encodeURIComponent(Qt.locale().name)));
            latest("/speech/catalog?locale=" + encodeURIComponent(Qt.locale().name)).success({ok:true, language:"en",
                recommended:"en_US-lessac-medium",
                languages:[{family:"de", name:"German"}, {family:"en", name:"English"}],
                voices:[{key:"en_GB-alan-low", name:"alan", family:"en", language:"English", country:"United Kingdom",
                         quality:"low", speakers:1, bytes:63000000, downloaded:true},
                        {key:"en_US-lessac-medium", name:"lessac", family:"en", language:"English", country:"United States",
                         quality:"medium", speakers:1, bytes:63200000, downloaded:false},
                        {key:"de_DE-thorsten-high", name:"thorsten", family:"de", language:"German", country:"Germany",
                         quality:"high", speakers:1, bytes:114000000, downloaded:false},
                        {key:"en_US-arctic-medium", name:"arctic", family:"en", language:"English", country:"United States",
                         quality:"medium", speakers:3, speaker_names:["awb", "F", "p225"], bytes:76000000, downloaded:false}]});
            const chooser = piperOptions.item;
            compare(chooser.shown.map(voice => voice.key), ["en_US-lessac-medium", "en_US-arctic-medium", "en_GB-alan-low"]);
            const lessac = findChild(view, "voice-en_US-lessac-medium");
            verify(findVisible(lessac, item => item.text === "Lessac · Recommended"));
            verify(findVisible(lessac, item => String(item.text).startsWith("English (United States) · good quality")));
            verify(findVisible(findChild(view, "voice-en_GB-alan-low"), item => item.text === "Alan · Downloaded"));
            findChild(view, "listen-en_US-lessac-medium").children[0].clicked();
            compare(latest("/speech/sample").body, {voice:"en_US-lessac-medium", speaker:0});
            // One sample at a time: while it plays the other play buttons are greyed out, and it can be stopped.
            latest("/speech/sample").success({ok:true, job:"sample-1"});
            const lessacListen = findChild(view, "listen-en_US-lessac-medium").children[0];
            const arcticListen = findChild(view, "listen-en_US-arctic-medium").children[0];
            verify(!arcticListen.enabled);
            verify(lessacListen.enabled);
            compare(lessacListen.text, "Stop");
            tryVerify(() => requestsAt("/speech/status?job=sample-1").length > 0, 2000);
            latest("/speech/status?job=sample-1").success({playing:false});
            verify(arcticListen.enabled);
            compare(lessacListen.text, "Listen");
            verify(!findVisible(view, item => String(item.text).includes("Stop the current reading")));
            // A voice pack: every speaker can be picked by a readable name, heard, and used.
            const arctic = findChild(view, "voice-en_US-arctic-medium");
            verify(findVisible(arctic, item => String(item.text).endsWith("3 voices in one: pick one")));
            const speakers = findChild(view, "speaker-en_US-arctic-medium");
            compare(speakers.model, ["Awb", "Female", "Speaker p225"]);
            speakers.activated(2);
            findChild(view, "listen-en_US-arctic-medium").children[0].clicked();
            compare(latest("/speech/sample").body, {voice:"en_US-arctic-medium", speaker:2});
            findChild(view, "useVoice-en_US-arctic-medium").clicked();
            latest("/speech/piper-voices").success({path:"/voices/en_US-arctic-medium/en_US-arctic-medium.onnx"});
            compare([latest("/settings").body.settings.voice.piper_model, latest("/settings").body.settings.voice.piper_speaker],
                    ["/voices/en_US-arctic-medium/en_US-arctic-medium.onnx", 2]);
            const firstVoice = latest("/settings");
            const useLessac = findChild(view, "useVoice-en_US-lessac-medium");
            compare(useLessac.text, "Download and use (64 MB)");
            useLessac.clicked();
            compare(latest("/speech/piper-voices").body, {voice:"en_US-lessac-medium"});
            latest("/speech/piper-voices").success({path:"/voices/en_US-lessac-medium/en_US-lessac-medium.onnx"});
            verify(latest("/settings") === firstVoice);
            firstVoice.success(firstVoice.body);
            const picked = latest("/settings");
            compare(picked.method, "PUT");
            compare([picked.body.settings.voice.speech_engine, picked.body.settings.voice.piper_model,
                     picked.body.settings.voice.piper_speaker], ["piper", "/voices/en_US-lessac-medium/en_US-lessac-medium.onnx", 0]);
            // Another language shows its own voices; the user's own file has its own, explained place.
            picked.success(picked.body);
            settingsRead().success({settings});
            findChild(view, "voiceLanguage").activated(0);
            compare(chooser.shown.map(voice => voice.key), ["de_DE-thorsten-high"]);
            verify(findChild(view, "useVoiceFile").visible);
            findChild(view, "otherVoices").clicked();
            verify(!piperOptions.visible);
            const setUpVoice = findChild(view, "setUpVoice");
            verify(setUpVoice.visible && setUpVoice.enabled && setUpVoice.primary);
            setUpVoice.clicked();
            const voiceSetup = latest("/speech/setup");
            verify(!!voiceSetup.body.locale);
            compare(setUpVoice.text, "Setting up the voice…");
            verify(!speechSave.enabled);  // busy
            voiceSetup.failure({error:"Check the internet connection, then try again."});
            verify(findChild(view, "readAloudFailure").visible);
            setUpVoice.clicked();
            latest("/speech/setup").success({ok:true, voice:"en_US-lessac-medium",
                settings:Object.assign({}, settings, {voice:{speech_engine:"piper", piper_model:"/voices/en_US-lessac-medium.onnx"}})});
            const voiceReady = findChild(view, "voiceReadyStatus");
            verify(voiceReady.visible && !setUpVoice.visible && !findChild(view, "readAloudFailure").visible);
            verify(findChild(view, "changeVoice").visible && !findChild(view, "otherVoices").visible);
            verify(findVisible(voiceReady, item => item.text === "Voice ready: en_US-lessac-medium"));
            verify(speechSave.enabled);
            speechSave.clicked();
            compare(stepCard.title, "What would you like to set up?");
            compare(findChild(view, "setupChoice-speech").hint, "Set up");
            choose("chat");
            latest("/setup/options").success({catalog_due:true, chat:{model:"old"}, threads:8, available_gib:20});
            const hardware = findChild(view, "chatHardwareSummary");
            verify(hardware.visible && hardware.text.includes("8 CPU threads") && hardware.text.includes("20 GiB RAM"));
            const refresh = latest("/setup/options/refresh");
            compare(refresh.body.force, false);
            const general = {model:"example", harder_questions:true, vision:true, memory_gib:8, download_gb:4, use_gpu:true};
            const light = {model:"small", memory_gib:4, download_gb:1, use_gpu:true};
            refresh.success({chat:general, quick:general, everyday:light, ssd_models:["test-ssd","future-ssd"], fitting_models:[general, light, {model:"another", harder_questions:true, download_gb:5, memory_gib:10}], gpu_name:"Integrated graphics", shared_budget:true, gpu_budget_gib:12});
            verify(hardware.text.includes("12 GiB of usable shared memory"));
            verify(!findChild(view, "installLocalStarter").visible);
            const install = findChild(view, "simpleLocalSetup");
            tryVerify(() => install.visible && install.width > 0);
            compare(install.nativeLook, !theme.mascot);
            verify(install.hint.includes("responsive everyday chat"));
            compare(install.accent, view.accent);
            const scanCount = requestsAt("/storage/ssds").length;
            const folderButton = findChild(view, "chatDownloadLocation");
            folderButton.clicked();
            latest("/storage?kind=models").success(storage);
            findVisible(view, item => item.objectName === "defaultDownloadFolder").clicked();
            compare(latest("/storage/check").body, {folder:"",kind:"models"});
            latest("/storage/check").success({ok:true,folder:"",free:200e9});
            settingsRead().success({settings:Object.assign({}, settings, {ui:Object.assign({}, settings.ui, {robot_mascot:!theme.mascot})})});
            const folderConfirm = findVisible(view, item => item.objectName === "useDownloadFolder");
            verify(!!folderConfirm);
            compare(folderConfirm.nativeLook, theme.mascot);
            findVisible(view, item => item.text === "Cancel").clicked();
            folderButton.clicked();
            settingsRead().success({settings});
            compare(requestsAt("/storage/ssds").length, scanCount);
            const online = findChild(view, "setupChatOnline");
            verify(online.visible && online.enabled);
            compare(online.parent, install.parent);
            const choices = Array.from(install.parent.children).filter(item => item.visible);
            compare(choices[choices.indexOf(install) + 1], online);
            tryVerify(() => online.y >= install.y + install.height);
            online.forceActiveFocus();
            keyClick(Qt.Key_Space);
            const presets = ["claude", "openai", "gemini"].map(id => ({
                id:id, title:id, base_url:"https://example.invalid/v1", privacy:"", key_steps:"",
                key_url:"https://example.invalid/keys", models:[{id:id + "-test", label:"Test model"}]
            }));
            latest("/models/presets").success({presets:presets});
            verify(!install.visible);
            findChild(view, "onlineProvider-claude").clicked();
            const key = findChild(view, "onlineProviderKey");
            verify(key.visible);
            key.text = "fixture-key";
            settingsRead().success({settings:Object.assign({}, settings, {ui:Object.assign({}, settings.ui, {robot_mascot:!theme.mascot})})});
            findChild(view, "onlineChooseModel").clicked();
            findChild(view, "onlineAddModel").clicked();
            const use = latest("/models/use");
            compare([use.body.preset, use.body.model, use.body.api_key], ["claude", "claude-test", "fixture-key"]);
            use.failure({error:"Fixture key refused"});
            back.clicked();
            verify(key.visible);
            back.clicked();
            verify(findChild(view, "onlineProvider-gemini").visible);
            findChild(view, "onlineProvider-openai").clicked();
            compare(key.text, "");
            key.text = "fixture-openai-key";
            key.editingFinished();
            latest("/models/probe").success({models:[{id:"codex-mini-test"}]});
            findChild(view, "onlineChooseModel").clicked();
            const another = findVisible(view, item => item.text === "Another model…");
            another.click();
            const codex = findVisible(view, item => item.text === "codex-mini-test");
            verify(!!codex);
            codex.clicked();
            findChild(view, "onlineAddModel").clicked();
            const openai = latest("/models/use");
            compare([openai.body.preset, openai.body.model], ["openai", "codex-mini-test"]);
            const withOpenAI = Object.assign({}, settings, {models:{
                local:{base_url:"http://localhost:11434/v1",model:"local-test"},
                online:{base_url:"https://api.openai.com/v1",model:"codex-mini-test"}
            }});
            openai.success({settings:withOpenAI, name:"online", message:"Provider connected."});
            tryVerify(() => online.visible && !!findVisible(view, item => item.text === "Configured · codex-mini-test"));
            settingsRead().success({settings:Object.assign({}, settings, {agent:{local_only:true}})});
            verify(!online.visible);
            settingsRead().success({settings:settings});
            tryVerify(() => online.visible && install.visible);
            verify(!findChild(view, "wizardYourModels").active);
            verify(!findChild(view, "wizardSsdCheck"));
            const browse = findChild(view, "browseChatModels");
            tryVerify(() => browse.visible && !findChild(view, "modelBrowserSearch"));
            browse.forceActiveFocus();
            keyClick(Qt.Key_Space);
            back.clicked();
            tryVerify(() => browse.visible && !findChild(view, "modelBrowserSearch"));
            browse.clicked();
            const search = findChild(view, "modelBrowserSearch");
            const purpose = findChild(view, "modelBrowserPurpose");
            const order = findChild(view, "modelBrowserOrder");
            verify(search.visible && install.visible);
            search.text = "missing";
            verify(!findChild(view, "browseModel-example"));
            search.text = "EXAM";
            verify(findChild(view, "browseModel-example").visible);
            search.text = "";
            order.currentIndex = 1;
            compare(order.parent.matches[0].model, "small");
            purpose.currentIndex = 3;
            compare(order.parent.matches.length, 2);
            verify(findChild(view, "browseModel-example").text.includes("recommended"));
            verify(findChild(view, "browseModel-another").visible);
            verify(!findChild(view, "browseModel-small"));
            purpose.currentIndex = 2;
            verify(!findChild(view, "browseModel-small"));
            settingsRead().success({settings:Object.assign({}, settings, {ui:Object.assign({}, settings.ui, {robot_mascot:!theme.mascot})})});
            const result = findChild(view, "browseModel-example");
            compare(result.nativeLook, theme.mascot);
            result.forceActiveFocus();
            keyClick(Qt.Key_Space);
            verify(install.text.includes("selected") && install.hint.includes("example"));
            install.clicked();
            compare(latest("/models/starter").body.model, "example");
            verify(latest("/models/starter").body.router);
            latest("/models/starter").failure({error:"Interrupted"});
            findChild(view, "restoreRecommendedModel").clicked();
            verify(install.text.includes("recommended"));
            compare(install.nativeLook, theme.mascot);
            install.forceActiveFocus();
            keyClick(Qt.Key_Space);
            compare(latest("/models/starter").body.model, "small");
            verify(latest("/models/starter").body.router);
            verify(!back.enabled);
            latest("/models/starter").failure({error:"Download interrupted"});
            compare(findChild(view, "simpleSetupProgress").text, "Download interrupted");
            verify(back.enabled && install.visible);
            install.clicked();
            latest("/models/starter").success({state:"done"});
            settingsRead().success({settings:Object.assign({}, settings, {
                models:{everyday:{model:"small", chat_router:true, base_url:"http://localhost:11434/v1"}},
                active_model:"everyday", model_order:["everyday"]})});
            tryVerify(() => install.visible && install.text.includes("stronger"));
            install.clicked();
            compare(latest("/models/starter").body.model, "example");
            verify(latest("/models/starter").body.specialist);
            latest("/models/starter").success({state:"done"});
            settingsRead().success({settings:Object.assign({}, settings, {
                models:{everyday:{model:"small", chat_router:true, base_url:"http://localhost:11434/v1"},
                        helper:{model:"example", base_url:"http://localhost:11434/v1"}},
                active_model:"everyday", model_order:["everyday","helper"]})});
            verify(!install.visible);
            const installed = {model:"small", source:"managed", size:1000000000, digest:"123", deletable:true, router:true};
            latest("/models/installed").success({models:[installed, {model:"outside-catalog", source:"managed", digest:"abc", deletable:true}]});
            const remove = findChild(view, "deleteInstalled-outside-catalog");
            verify(remove.visible);
            remove.clicked();
            const keep = findChild(view, "keepInstalled-outside-catalog");
            verify(keep.visible);
            keep.clicked();
            compare(requestsAt("/models/installed/delete").length, 0);
            remove.clicked();
            settingsRead().success({settings:Object.assign({}, settings, {ui:Object.assign({}, settings.ui, {robot_mascot:!theme.mascot})})});
            const confirm = findChild(view, "confirmDelete-outside-catalog");
            verify(confirm.visible);
            confirm.forceActiveFocus();
            keyClick(Qt.Key_Space);
            compare(latest("/models/installed/delete").body.digest, "abc");
            compare(latest("/models/installed/delete").body.source, "managed");
            latest("/models/installed/delete").success({chat_ready:true});
            latest("/models/installed").success({models:[installed]});
            verify(findChild(view, "deleteInstalled-small").visible);
            back.clicked();
            choose("files");
            compare(latest("/search/choices").body.role, "file_search");
            back.clicked();
            choose("web");
            compare(latest("/search/choices").body.role, "web_search");
            latest("/search/choices").success({choices:[{id:"demo", title:"Example", recommended:true,
                ready:true, privacy:"", detail:"Web search", problem:"", inputs:[{name:"SEARXNG_CONTACT",
                label:"Contact (optional)", secret:false, optional:true, value:"", help_url:"",
                help:"Only needed for results from Wikipedia and OpenStreetMap."}]}]});
            // An optional field: named above the box, explained under it, and the choice usable while empty.
            const contact = findChild(view, "choiceInput-demo/SEARXNG_CONTACT");
            verify(contact.visible);
            verify(findChild(contact, "choiceInputHelp").visible);
            compare(findChild(contact, "choiceInputHelp").text, "Only needed for results from Wikipedia and OpenStreetMap.");
            const chooseDemo = findChild(view, "chooseSource-demo");
            verify(chooseDemo.enabled);
            compare(chooseDemo.text, "Use this one");
            compare(chooseDemo.icon.name, "go-next");  // no check mark before it is chosen
            chooseDemo.clicked();
            compare(latest("/search/use").body.inputs.SEARXNG_CONTACT, "");
            latest("/search/use").success({settings: Object.assign({}, settings, {roles:{web_search:{server:"example"}}})});
            // The list is read again and the chosen source says it is in use, with no button.
            latest("/search/choices").success({choices:[{id:"connected:example", title:"example", recommended:true,
                ready:true, privacy:"", detail:"Your current search source.", problem:"", inputs:[]}]});
            tryVerify(() => findChild(view, "sourceInUse-connected:example").visible);
            verify(!findChild(view, "chooseSource-connected:example").visible);
            back.clicked();
            compare(findChild(view, "setupChoice-web").hint, "Set up");
            verify(finish.visible && finish.enabled);
            tryVerify(() => finish.width > 0 && finish.height > 0);
            waitForRendering(finish);
            mouseClick(finish);
            const save = latest("/ui");
            verify(save.body.changes.first_run_skipped);
            save.success({ui: Object.assign({}, session.ui, {first_run_skipped:true})});
            verify(!view.firstRunWizardOpen);
            verify(field.visible);
            session.needsSetup = false;
        }

        function test_reopenSetupAfterFirstRun_data() {
            return [{tag:"configured", model:true, completed:true}, {tag:"skipped", model:false, completed:true},
                    {tag:"existing model", model:true, completed:false}];
        }
        function test_reopenSetupAfterFirstRun(previous) {
            session.stopFinding();
            const original = session.ui;
            session.uiLoaded = true;
            session.needsSetup = !previous.model;
            session.ui = Object.assign({}, original, {storage_setup_complete:true, first_run_skipped:previous.completed, robot_style:"orbit", robot_mascot:true});
            try {
                // The wizard is reopened from the right-click menus or Settings (main.qml `openSetup`),
                // never from a button on the start screen.
                verify(!findChild(view, "reopenSetupWizard"));
                const leave = findChild(view, "leaveSetupWelcome");
                const start = findChild(view, "startFirstRunSetup");
                verify(!view.firstRunVisible && findChild(view, "assistantWelcome").buttons.length > 0);
                session.showTasks();
                view.openSetup();
                verify(!session.showingTasks && view.welcomeVisible);
                verify(findChild(view, "robot-orbit").checked);
                verify(leave.visible && start.visible && start.enabled);
                leave.click();
                verify(!view.firstRunVisible);
                view.openSetup();
                session.ui = Object.assign({}, session.ui, {robot_mascot:false});
                verify(start.nativeLook && start.contentItem.visible);
                start.click();
                const settings = {agent:{}, ui:session.ui, roles:{}, voice:{}, models:previous.model ? {existing:{}} : {}};
                settingsRead().success({settings});
                const chat = findChild(view, "setupChoice-chat");
                verify(chat.visible && chat.nativeLook);
                if (previous.model) compare(chat.hint, "existing");
                verify(session.requests.every(r => r.method === "GET" || r.path === "/storage/ssds"));
                if (!previous.model) {
                    findChild(view, "firstRunBack").click();
                    verify(start.visible && leave.visible);
                    start.click();
                    settingsRead().success({settings});
                    verify(findChild(view, "setupChoice-chat").enabled);
                }
                const finish = findChild(view, "finishFirstRunSetup");
                verify(finish.visible && finish.enabled);
                finish.click();
                if (!previous.completed) latest("/ui").success({ui:Object.assign({}, session.ui, {first_run_skipped:true})});
                else compare(requestsAt("/ui").length, 0);
                verify(!view.firstRunWizardOpen && !view.firstRunVisible && !view.revisitingSetup);
                view.openSetup();
                start.click();
                settingsRead().success({settings});
                view.openSetup();  // an open wizard keeps its place
                verify(view.firstRunWizardOpen && findChild(view, "firstRunStepCard").visible);
            } finally {
                view.revisitingSetup = false;
                view.firstRunWizardOpen = false;
                session.needsSetup = false;
                session.ui = original;
            }
        }

        function test_welcome_theme_applies_look_and_sounds_before_setup() {
            const original = session.ui;
            try {
                session.stopFinding();
                session.needsSetup = true;
                session.uiLoaded = true;
                const sounds = {open:{enabled:false, theme:"pip"}, reminder:{enabled:true, theme:"nixie"}};
                session.ui = Object.assign({}, original, {first_run_skipped:false, robot_mascot:true,
                    robot_style:"pip", sounds_follow_mascot:false, event_sounds:sounds});
                const start = findChild(view, "startFirstRunSetup");
                verify(start.visible);
                verify(!findChild(view, "followMascotSounds").visible);
                const wand = findChild(view, "robot-wand");
                wand.clicked();
                verify(!start.enabled);
                const change = latest("/ui");
                compare(change.body.changes, {robot_mascot:false, event_sounds:{open:{theme:"wand"}, reminder:{theme:"wand"}}});
                change.failure({error:"Try again"});
                verify(start.enabled);
                compare(findChild(view, "assistantWelcome").themeError, "Try again");
                wand.clicked();
                latest("/ui").success({ui:Object.assign({}, session.ui, {robot_mascot:false,
                    event_sounds:{open:{enabled:false, theme:"wand"}, reminder:{enabled:true, theme:"wand"}}})});
                compare(start.nativeLook, true);
                verify(wand.checked && start.enabled);
                tryVerify(() => start.visible && start.contentItem?.visible && start.background?.visible
                          && start.width > 0 && start.height > 0, 1000, "Native must show the Next button and its label");
                findChild(view, "robot-orbit").clicked();
                compare(latest("/ui").body.changes, {robot_mascot:true, robot_style:"orbit",
                    event_sounds:{open:{theme:"orbit"}, reminder:{theme:"orbit"}}});
                latest("/ui").success({ui:Object.assign({}, session.ui, {robot_mascot:true, robot_style:"orbit"})});
                verify(findChild(view, "robot-orbit").checked && !start.nativeLook);
                wand.clicked();
                latest("/ui").success({ui:Object.assign({}, session.ui, {robot_mascot:false})});
                waitForRendering(start);
                mouseClick(start);
                verify(view.firstRunWizardOpen);
            } finally {
                view.firstRunWizardOpen = false;
                session.ui = original;
                session.needsSetup = false;
            }
        }

        // What Settings used to hold is now in the wizard, added to its steps: Settings opens a step directly
        // ("setup:<step>"), Web search has Turn off and the browser results, File search has Turn off, and
        // Chat lists the user's models to reorder, test and remove.
        function test_the_wizard_also_holds_what_settings_had() {
            session.stopFinding();
            session.needsSetup = false;
            session.uiLoaded = true;
            try {
                view.openSetup("web");
                verify(view.firstRunWizardOpen);
                const stepCard = findChild(view, "firstRunStepCard");
                const settings = {agent:{}, ui:Object.assign({}, session.ui, {search_bookmarks:true,storage_setup_complete:false}), voice:{},
                                  models:{lab:{provider:"openai_compatible", base_url:"http://192.168.1.50:11434/v1", model:"qwen3:14b"},
                                          savedClaude:{base_url:"https://api.anthropic.com/v1",model:"claude-test"}},
                                  model_order:["lab"], auto_rank_models:true,
                                  roles:{web_search:{server:"web", tool:"search"}, file_search:{server:"files", tool:"find"}}};
                settingsRead().success({settings});
                compare(stepCard.title, "Storage");
                latest("/storage?kind=models").success({folder:"/test/ssd",free:200e9});
                latest("/storage/ssds").success({drives:[]});
                findChild(view, "saveSetupStep").clicked();
                latest("/ui").success({ui:Object.assign({}, settings.ui, {storage_setup_complete:true})});
                compare(stepCard.title, "Web search");
                const shown = name => findVisible(stepCard, item => item.objectName === name);
                verify(shown("turnOff-web_search"));
                verify(shown("wizardBrowserResults"));
                verify(shown("browserBookmarks").checked);
                findChild(view, "firstRunBack").clicked();
                findChild(view, "setupChoice-files").clicked();
                verify(shown("turnOff-file_search"));
                findChild(view, "firstRunBack").clicked();
                verify(findChild(view, "setupChoice-chat").hint.includes("claude-test"));
                findChild(view, "setupChoice-chat").clicked();
                latest("/models/presets").success({presets:[{title:"Claude",base_url:"https://api.anthropic.com/v1"}]});
                verify(findVisible(stepCard, item => item.text === "Claude connected · claude-test"));
                verify(findVisible(stepCard, item => item.text === "Configured · qwen3:14b"));
                verify(!shown("wizardYourModels"));
                verify(!shown("chatRouterPicker"));
                verify(findVisible(stepCard, item => item.text === "Chat is ready"));
            } finally {
                view.firstRunWizardOpen = false;
                view.setupStep = "";
            }
        }

        function data(sites, searches) {
            return { sites, searches, history_enabled: session.ui.search_history, search_clear_revision: 0 };
        }

        function init() {
            session.stopFinding();
            view.clearInput();
            session.searchSetup = null;
            session.libraryReady = false;
            session.webStartData = {};
            session.ui = Object.assign({}, session.ui, { search_history: true });
            session.requests = [];
            edits.clear();
            session.startFinding("web");
            view.focusInput();
            verify(view.webStartVisible);
            compare(session.webStartLoading, true);
        }

        function test_openAndRepeatFromKeyboard() {
            latest("/web/start").success(data([site], [query]));
            tryVerify(() => !!findChild(view, "webSite-" + site.host));
            compare(view.webStartIndex, -1);
            keyClick(Qt.Key_Return);
            compare(requestsAt("/open").length, 0);
            keyClick(Qt.Key_Down);
            compare(view.webStartIndex, 0);
            keyClick(Qt.Key_Return);
            compare(latest("/open").body.location, site.location);
            compare(requestsAt("/web/search/remember").length, 0);
            keyClick(Qt.Key_Down);
            compare(view.webStartIndex, 1);
            keyClick(Qt.Key_Return);
            compare(view.inputText, query);
            compare(edits.signalArguments[edits.count - 1][0], query);
            compare(latest("/web/search/remember").body.query, query);
            compare(view.webStartVisible, false);
            compare(requestsAt("/open").length, 1);
        }

        function test_menuFromFieldSavesAndRejectsOlderRead() {
            latest("/web/start").success(data([site], []));
            keyClick(Qt.Key_Down);
            keyClick(Qt.Key_F10, Qt.ShiftModifier);
            const menu = findChild(view, "webSiteMenu");
            tryCompare(menu, "opened", true);
            mouseClick(menu.itemAt(0));
            const pin = latest("/web/site");
            compare(pin.body.action, "pin");
            compare(pin.body.url, site.location);
            compare(requestsAt("/open").length, 0);
            session.loadWebStart();
            const earlier = latest("/web/start");
            pin.success(data([Object.assign({}, site, { pinned: true })], []));
            earlier.success(data([site], []));
            compare(session.webStartData.sites[0].pinned, true);
        }

        function test_guided_web_setup_retries_original_query() {
            session.searchSetup = {web_search: false};
            view.setInput(query);
            const trigger = findChild(view, "setUpFinder");
            tryVerify(() => trigger.visible && trigger.height > 0 && trigger.parent.height >= trigger.height);
            waitForRendering(trigger);
            mouseClick(trigger);
            compare(view.setupFeature, "web_search");
            const offer = latest("/search/choices");
            compare(offer.body.role, "web_search");
            offer.success({choices: [{id:"demo", title:"Example Search", detail:"Web search", inputs:[],
                ready:true, privacy:"Queries go to Example", problem:"", recommended:true}]});
            const use = findChild(view, "chooseSource-demo");
            verify(use);
            mouseClick(use);
            latest("/search/use").failure({error:"Could not connect"});
            compare(view.setupFeature, "web_search");
            compare(view.inputText, query);
            mouseClick(use);
            latest("/search/use").success({settings:{}});
            compare(view.setupFeature, "");
            compare(view.inputText, query);
            verify(latest("/search/web?q=" + encodeURIComponent(query)));
        }

        function test_library_setup_returns_to_offline_lookup() {
            session.searchSetup = {web_search:true};
            view.setInput(query);
            const trigger = findChild(view, "setUpLibrary");
            tryVerify(() => trigger.visible && trigger.height > 0 && trigger.parent.height >= trigger.height);
            waitForRendering(trigger);
            mouseClick(trigger);
            compare(view.setupFeature, "library");
            latest("/library").success({set_up:true, books:["wikipedia_de_all_mini"], missing:[], folders:["/books"],
                                       archives:[{book:"wikipedia_de_all_mini", title:"Wikipedia", edition:"Introductions only",
                                                  size:2048, build:"2026-10", folder:"/books"}],
                                       download:{state:"idle"}});
            compare(view.setupFeature, "");
            verify(session.libraryReady);
            verify(latest("/library/search?q=" + encodeURIComponent(query)));
        }

        // Find a file finds documents by what they say too, in the same list: filename matches first, then
        // documents matching by content as they arrive, each file once, whichever answer comes first.
        function test_file_finder_also_finds_documents_by_their_contents() {
            session.startFinding("files");
            verify(!findChild(view, "openMeaningSearch"));  // no separate "Find by meaning" any more
            const query = "photos of a sick dog";  // photos are searched only when the text asks for them
            session.photosReady = true;  // photo search through Immich is on
            view.setInput(query);
            session.search(query);  // what a pause in typing starts
            tryVerify(() => requestsAt("/search/documents?limit=" + session.searchLimit + "&q=" + encodeURIComponent(query)).length > 0);
            const named = {kind: "file", title: "dog.txt", location: "/home/user/dog.txt"};
            const vet = {kind: "file", title: "vet-letter.pdf", location: "/home/user/vet-letter.pdf", source: "semantic",
                         snippet: "Bring Rex in for his antibiotics twice a day."};
            const twice = Object.assign({}, named, {source: "semantic", snippet: "dog"});
            latest("/search/documents?limit=" + session.searchLimit + "&q=" + encodeURIComponent(query))
                .success({hits: [twice, vet]});  // the content matches answer first
            compare(session.fileHits.map(hit => hit.location), [named.location, vet.location]);
            latest("/search?limit=" + session.searchLimit + "&q=" + encodeURIComponent(query)).success({hits: [named]});
            compare(session.fileHits.map(hit => hit.location), [named.location, vet.location]);  // dog.txt once
            compare(session.fileHits[0].source, undefined);  // found by its name, listed as such
            compare(session.fileHits[1].snippet, vet.snippet);
            latest("/quick?scope=files&q=" + encodeURIComponent(query)).success({results: []});  // apps and settings: none
            verify(session.searching);  // the photos have not answered yet
            const photo = {kind: "photo", id: "a1", title: "IMG_0001.jpg", immich_url: "http://127.0.0.1:2283/photos/a1",
                           location: "", thumbnail: "", taken: "2025-07-04T10:00:00.000Z", place: "Seattle", people: []};
            latest("/photos/search?limit=" + session.searchLimit + "&q=" + encodeURIComponent(query)).success({hits: [photo]});
            verify(!session.searching);  // all four answered
            compare(session.hits[session.hits.length - 1].kind, "photo");  // the Photos group comes after the files
            compare(session.hits.length, 3);
            session.photosReady = false;
            session.stopFinding();
        }

        function test_library_archives_can_be_updated_once_without_enabling_the_schedule() {
            // Tall enough that the whole update section shows without scrolling: Qt does not deliver a click to
            // the part of a button a scrolling page has clipped, and its foot sat just past it at the default
            // height once the input box grew to hold fingertip-sized buttons.
            const height = view.heightInGridUnits;
            view.heightInGridUnits = 32;
            session.searchSetup = {web_search:true};
            view.setInput(query);
            const trigger = findChild(view, "setUpLibrary");
            tryVerify(() => trigger.visible && trigger.height > 0 && trigger.parent.height >= trigger.height);
            waitForRendering(trigger);
            mouseClick(trigger);
            tryCompare(view, "setupFeature", "library");
            // In use, but its drive is not connected: not "set up", yet its updates can still be arranged.
            const status = {set_up:false, folders:["/books"], books:["wikipedia_de_all_mini"], archives:[],
                            missing:["Wikipedia"], auto_update:false, download:{state:"idle"}};
            latest("/library").success(status);
            const check = findChild(view, "checkLibraryNow");
            const monthly = findChild(view, "monthlyLibraryUpdates");
            verify(check.visible && monthly.visible && !monthly.checked);
            waitForRendering(check);
            mouseClick(check);
            const checkRequest = latest("/library/update-now");
            compare(checkRequest.body, {download:false});
            checkRequest.success({started:false, bytes:2 * 1024 * 1024 * 1024,
                                  available:[{book:"wikipedia_de_all_mini", title:"Wikipedia", file:"new.zim",
                                              bytes:2 * 1024 * 1024 * 1024}]});
            latest("/library").success(status);
            compare(findChild(view, "libraryCheckResult").text, "Newer editions: Wikipedia (2 GB).");
            const download = findChild(view, "downloadLibraryUpdate");
            verify(download.visible);
            waitForRendering(download);
            mouseClick(download);
            compare(latest("/library/update-now").body.download, true);
            compare(requestsAt("/library/auto-update").length, 0);
            latest("/library/update-now").success({started:true});
            latest("/library").success(status);
            mouseClick(monthly);
            compare(latest("/library/auto-update").body.enabled, true);
            latest("/library/auto-update").success({});
            latest("/library").success(Object.assign({}, status, {auto_update:true}));
            const automatic = findChild(view, "downloadLibraryMonthly");
            verify(automatic.visible && !automatic.checked);
            waitForRendering(automatic);
            mouseClick(automatic);
            compare(latest("/library/auto-update").body, {enabled:true, download:true});
            latest("/library/auto-update").success({});
            latest("/library").success(Object.assign({}, status, {auto_update:true, download_monthly:true}));
            mouseClick(monthly);
            compare(latest("/library/auto-update").body.enabled, false);
            view.heightInGridUnits = height;
        }

        function test_clearDropsOutstandingReadAndWriteResponses() {
            latest("/web/start").success(data([site], [query]));
            session.loadWebStart();
            const staleRead = latest("/web/start");
            session.changeWebSite(site.location, "pin");
            const staleWrite = latest("/web/site");
            verify(session.applyHistoryClears({ search_clear_revision: session.searchClearRevision + 1 }));
            staleRead.success(data([site], [query]));
            staleWrite.success(data([site], [query]));
            compare((session.webStartData.searches || []).length, 0);
            const refresh = latest("/web/start");
            verify(refresh !== staleRead);
            refresh.success(data([Object.assign({}, site, { pinned: true })], []));
            compare(session.webStartData.sites[0].pinned, true);
        }

        function test_disableHistoryWhileSaving() {
            latest("/web/start").success(data([site], []));
            session.changeWebSite(site.location, "hide");
            const write = latest("/web/site");
            const before = data([site], []);
            session.ui = Object.assign({}, session.ui, { search_history: false });
            latest("/web/start").success(data([], []));
            write.success(before);
            compare((session.webStartData.sites || []).length, 0);
        }
    }
}
