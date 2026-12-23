/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages

/**
 * Non-visual owner of one conversation with the per-user daemon.
 *
 * Holds everything CompactRepresentation.qml and
 * ResultsPopup.qml display: the conversation `entries`, the busy flag, the
 * daemon status and the file finder's current matches. It talks to the
 * daemon (`/health`, `/search`, `/open`, `/ask`, `/cancel`, `/approve`)
 * through its own DaemonClient.qml, which delegates to the Rust client. main.qml creates exactly one instance and supplies `configuredUrl`.
 * `needsSetup` is true while the daemon reports that no AI model is chosen.
 * `models` is the user's AIs in order (`{name, online}`, from `/health`), and
 * `chatModel` the one picked for this chat in the popup's ModelPicker.qml
 * ("" = their usual order). It is sent with every request of the chat, the
 * daemon keeps it with the conversation, and opening a saved chat restores
 * it; a new chat starts on "", and a pick whose AI was removed falls back
 * to "".
 * `ui` is Happy Bot's look and feel (the daemon's `ui` settings,
 * src/happy_bot/ui_settings.py): the mascot, the popup's size, search while
 * typing, the floating Happy Bot's look and place. It comes with `/health`,
 * so the panel widget and the app always use the same values;
 * `saveUi(changes)` changes some of them (`POST /ui`). Until the first
 * answer it holds the defaults.
 * `helpWith` is the application the user was in (`{app, class, title, window}`,
 * from `/context/app`, empty when the user's privacy setting turned it off)
 * when Happy Bot was opened (`captureApplication`), or null. While set, it is sent with every request
 * as `about_window`, so the user never has to say which application they
 * mean; the welcome screen's help shortcut names it (AssistantWelcome.qml),
 * and it does not limit what they can ask about. `helpChat` is set when the
 * chat was started from that shortcut: its requests also carry
 * `full_context` and `walkthrough` (the answer comes one step at a time,
 * with Next step and I don’t see that under it, ResultsView.qml), so the daemon adds the selected text, the window's controls
 * and its open file (src/happy_bot/app_context.py, which also decides which
 * AI may see any of it). Choosing that shortcut also calls `captureForHelp`,
 * which asks for a screenshot of the application (`POST /context/screenshot`)
 * to preview locally before the first question. Nothing is captured when Happy Bot opens. A new or
 * reopened chat clears `helpChat`. Every way of opening Happy Bot notes the
 * application (`captureApplication`), the panel included.
 *
 * Conversation: `ask` posts to `/ask`, which answers with a server-sent
 * event stream. The Rust client decodes the stream and `applyEvent`
 * turns them into `entries`. Each entry is `{kind, text, stage, callId,
 * approvalId, detail, canRemember, started, progress, card}` (`stage`, not `state`, because every QML
 * item already has a `state` property):
 *
 * - kind "user", "assistant" (Markdown, grows as text streams in), "notice"
 *   and "error" use `text`. When a request ends, every change the daemon
 *   reports as not done (failed, declined by the user, not run) becomes a
 *   "Not done: …" notice after the answer, followed by which model answered
 *   and the tokens (and cost, for a priced model) it used. A "notice" event
 *   (for example, the fallback model answered instead) is shown as is.
 * - kind "tool" is one tool call: `text` is its display name, `stage` is
 *   "running", "ok" or "failed", `callId` links the result to the call,
 *   `started` is when it began (ms since the epoch, for the elapsed-time
 *   display) and `progress` the latest status line it reported. `card` is
 *   the JSON of the card the daemon sent with a successful result (the
 *   weather, drawn by WeatherCard.qml), or "".
 * - kind "approval" is a tool call waiting for the user. The call's own
 *   "tool" entry turns into it in place, so one action is one row: `text`
 *   says what will run, `detail` why it needs approval, `approvalId` is what
 *   `answerApproval` sends back, `canRemember` whether "allow for this
 *   session" may be offered, and `stage` is "waiting". When the user allows
 *   it the row becomes a running "tool" again and finishes like any other
 *   step; any other answer leaves the card showing that outcome ("deny",
 *   "timeout", "cancelled"). `pendingApprovals` counts the waiting ones so
 *   the panel can draw attention.
 * - kind "restart" is the error the daemon sends when Happy Bot's own local
 *   model got stuck (code `local_engine_stuck`): `text` is its sentence,
 *   `detail` the engine's own words. `restartLocalEngine` restarts the engine
 *   when the card's button is pressed; `stage` follows it ("restarting",
 *   "restarted", "failed" with the reason in `progress`).
 *
 * The daemon keeps the history; `conversationId` (from the stream's first
 * event) is sent with follow-ups and cleared by `newChat`.
 *
 * Saved conversations: `history` is the daemon's list of saved
 * conversations (`{id, title, updated, requests}`, newest first), refreshed
 * by `refreshHistory` after every request and when the popup opens.
 * `openConversation(id)` loads one and redraws it by replaying its saved
 * events through `applyEvent` (`replay`), so a reopened conversation looks
 * exactly as it did and the next request continues it. Anything that was
 * still waiting when it was saved is shown as not completed.
 * `pinConversation` pins one (listed first, never expired);
 * `deleteConversation` removes one; deleting the open one starts a new one. `cancel` aborts
 * the request, which makes the daemon stop the turn.
 *
 * Searching: `search(text)` looks up what is on this computer, with no
 * model. main.qml decides when (typing in the panel's search bar, or in
 * the popup's finders). It asks the daemon for quick results (`/quick`: answers,
 * installed applications, settings pages, saved conversations; narrowed by `scope`
 * for each finder, src/happy_bot/quick_results.py `SCOPES`;
 * `quickHits`) and for at most `searchLimit` file matches (`/search`;
 * `fileHits`) at once; `hits` is both, each kind together in the order
 * they are listed under their headings, applications first
 * (`Look.groupHits`). The popup has three finders, opened from its welcome
 * screen by `startFinding(kind)` until `stopFinding` (`finder` says which,
 * `finding` whether one is open): "Find a file" ("files") searches as the
 * panel bar does without answers, characters or instant commands, and also asks for the documents whose contents
 * match (`/search/documents`, from 3 characters, when a document index is
 * set up): they join `fileHits` after the filename matches as they arrive,
 * each file once, with the matching passage as its snippet. With photo search
 * set up (`photosReady`), and text that asks for photos (`Look.asksForPhotos`:
 * "photos of the dog"), it also asks for photos (`/photos/search`): from the
 * user's Immich, by what they show or who is in them, or from Happy Bot's own
 * photo search, by date, place, camera and folder (`photoHits`), under their
 * own heading with thumbnails. "Calculate" ("calculate") asks only for answers
 * and characters (no file, document or photo search); choosing one copies it
 * and adds it to `recentAnswers`, which the empty page shows instead of recent
 * items. On the start screen (`onStartScreen`), `matchStart` looks up the typed
 * text (`/quick?scope=start`, kept in `startMatch` for the welcome): an instant
 * command, which main.qml runs on Enter instead of asking the assistant, and
 * an answer or characters, shown right away (Enter then opens the Calculate
 * page with the text), and matching applications (Enter starts the first when
 * the text is the start of its name).
 * "Search the web" ("web") opens with pinned and
 * frequent sites and submitted searches from /web/start. As you type it shows matching
 * bookmarks and visited websites (`/quick`, only those kinds) and web pages
 * from the user's web search tool (`/search/web`, from `WEB_MIN_CHARS`
 * characters; hits marked `source: "web"`) instead of files. When the
 * user's offline library is set up (`libraryReady`, from `/health`), the
 * web finder also searches it (`/library/search`, `libraryHits`; hits marked
 * `source: "library"`, their `location` the page's path in the archive
 * `archive`, named for the user by `shelf`), and its pages are listed under
 * their own heading before the web's pages.
 * A library hit opens in `reader` (LibraryReader.qml), which the view shows instead of the
 * matches until it is closed; leaving the finder closes it too. `searching` is true until
 * both replies are in and `searchedText` is the text they are for, so Enter
 * typed before the results can wait for them. A quick hit has `kind`
 * "quick" and an `action`; `activateQuick` carries it out (an instant
 * command runs in the daemon), and also a file match's actions (show in the
 * file manager, copy the path, send it to the phone). `appInfo` and
 * `appAction` serve an application result's menu (`/quick/app`: update,
 * uninstall, start at login; src/happy_bot/app_actions.py).
 * Before anything is typed in the panel bar or a finder, `showRecent`
 * asks for the suggestions (`/quick/recent`: recent applications, files, settings, chats,
 * and websites when switched on; the web finder keeps only the websites); while they are shown `showingRecent` is
 * true and `hits` holds them instead of matches. Searching or `clearSearch`
 * ends that. Replies can
 * arrive out of order, so each request carries a sequence number and a
 * reply is applied only if it is the newest one sent. A file hit is
 * `{title, location, snippet, kind}`; `searchError`/`searchErrorCode` carry
 * the daemon's message and code ("not_configured", "tool_failed") when the
 * finder's last file search failed (outside the finder a failed file search
 * just shows no files).
 *
 * Fixing selected text: `startFixing` (the "Fix selected text" shortcut) leaves any finder and has
 * `selectionFix` (SelectionFix.qml) read the noted text; while its `fixing` is set the open view shows
 * SelectionFixCard.qml. A new or reopened chat ends it (`selectionFix.stop`).
 *
 * System info: `showSystemInfo` (the start screen's optional button) sets
 * `showingSystem`, which makes the view show SystemInfoView.qml, until
 * `closeSystemInfo`, a finder, or a chat opened.
 *
 * Talking: `talk` asks the daemon to listen (`POST /voice/listen`, which
 * records until the user pauses and returns the text Whisper or another
 * speech service heard); `stopListening` ends it early. `voiceEnabled`
 * (from `/health`) says whether the microphone button shows; `listening`
 * whether it is recording now.
 *
 * Nothing here blocks: all requests are asynchronous on the GUI thread. A
 * failed or unreachable daemon sets `status` to "offline" and adds an error
 * entry instead of throwing. `status` is one of "starting", "idle",
 * "thinking" or "offline".
 */
Item {
    id: session

    property alias configuredUrl: client.configuredUrl
    property bool needsSetup: false
    property string status: "starting"
    property string statusText: Messages.i18n("Starting")
    property string activityDetail: ""
    property string activityModel: ""
    property double activitySince: 0
    property string toolActivity: ""
    property string toolDetail: ""
    property bool busy: false
    property string conversationId: ""
    property string conversationTitle: ""
    property double conversationCreatedAt: 0
    property var models: []
    property var stagedByChat: ({})
    readonly property string stagingKey: chatParked ? "" : conversationId
    readonly property var staged: stagedByChat[stagingKey] || []
    property string attachmentError: ""
    property string messageError: ""
    property int stageRevision: 0
    property bool checkingFiles: false
    property string sentDraft: ""
    property string sentKey: ""
    property var sentFiles: []
    signal recoverDraft(string message)
    readonly property bool incompatibleImage: staged.some(item => item.kind === "image")
        && !models.some(item => item.vision && !item.unavailable && (!chatModel || item.name === chatModel))

    function setStaged(key, files) {
        const next = Object.assign({}, stagedByChat)
        if (files.length) next[key] = files
        else delete next[key]
        stagedByChat = next
    }

    function stageFiles(paths) {
        if (busy || checkingFiles || !paths.length) return
        const revision = ++stageRevision
        const key = stagingKey
        const all = Array.from(new Set(staged.map(item => item.path).concat(paths)))
        checkingFiles = true
        attachmentError = ""
        request("POST", "/attachments/preview", {paths: all}, data => {
            if (revision !== stageRevision) return
            checkingFiles = false
            setStaged(key, data.items.map((item, index) => Object.assign({}, item, {path: all[index]})))
        }, data => {
            if (revision !== stageRevision) return
            checkingFiles = false
            attachmentError = data.error
        })
    }

    function restoreFailedRequest() {
        if (!sentDraft) return
        if (sentKey !== conversationId) setStaged(sentKey, [])
        setStaged(conversationId, sentFiles)
        saveChatDraft(conversationId, sentDraft)
        recoverDraft(sentDraft)
        sentDraft = ""
    }

    property string chatModel: ""
    property var contextUsage: null
    readonly property var contextModel: models.find(item => item.name === (chatModel || contextUsage?.model))
        ?? models[0] ?? null
    property int contextRevision: 0
    onChatModelChanged: {
        contextUsage = null;
        refreshContextUsage();
    }

    function refreshContextUsage() {
        const revision = ++session.contextRevision;
        if (!session.models.length || session.busy)
            return;
        const params = "?id=" + encodeURIComponent(session.conversationId)
            + "&model=" + encodeURIComponent(session.chatModel);
        request("GET", "/context/usage" + params, null, data => {
            if (!session.busy && revision === session.contextRevision)
                session.contextUsage = data.context_usage?.model ? data.context_usage : null;
        }, () => {});
    }
    property var helpWith: null
    property string helpWithIcon: ""  // the application's icon name, for the welcome screen only
    property bool helpChat: false  // this chat began with "Help with …": requests carry the full context
    property bool locatingApplication: false
    property int applicationLookup: 0
    property var helpWindow: null  // the target chosen on the tile, retained for follow-up questions
    property var helpDraft: null  // the capture in progress or the preview awaiting a question
    property bool includeHelpScreenshot: true
    // Whether an AI that may see this Help screenshot will answer: the chat's chosen model, or any
    // allowed one (`/context/screenshot`'s `models`). Otherwise the screenshot is never sent.
    readonly property bool helpScreenshotShareable: chatModel ? (helpDraft?.models || []).includes(chatModel)
                                                              : (helpDraft?.models || []).length > 0
    property string helpAction: ""  // point/crop selection, or applying an edit
    property string helpEditProblem: ""
    readonly property bool capturing: helpDraft?.loading === true
    readonly property bool helpPending: capturing || helpAction !== ""
    property var ui: ({
        robot_mascot: true, robot_style: "pip", mascot_animations: true, mascot_nudges: true, robot_sounds: false,
        popup_width: 30, popup_height: 26,
        floating_docked: false, floating_size: 100, floating_opacity: 40, floating_x: -1, floating_y: -1,
        imported: [], start_screen: ["files", "web", "calculate", "help", "calendar"], start_screen_places: {},
        start_greeting: true
    })
    property var nudges: []  // Active conditions from the shared icon activity stream.
    property bool showingTasks: false
    property bool showingPictures: false  // the start screen's "Make a picture" page (MakePicture.qml)
    property string pictureSession: ""  // the picture session it shows ("" for a new one; picture_sessions.py)
    property bool showingSystem: false  // the start screen's System info view is shown (SystemInfoView.qml)
    property bool showingCalendar: false  // the start screen's date and time page is shown (CalendarView.qml)
    property bool showingQuickSettings: false  // the start screen's quick settings are shown (QuickSettings.qml)
    property bool uiLoaded: false
    property var missing: []  // features this system does not have yet, by id (crates/daemon/src/session/absent.rs)
    property bool autoConnect: true
    // Talking: the microphone button shows when the user switched voice on and set a speech service
    // (`voice` in /health); `listening` while the daemon records and turns speech into text.
    property bool voiceEnabled: false
    property bool listening: false
    property string voiceProblem: ""  // the last listening problem, shown in the field for a few seconds

    readonly property ListModel entries: ListModel {}
    property var history: []
    property bool chatParked: false
    property var chatDrafts: ({})
    property int conversationLoad: 0
    property string loadingChatId: ""
    onConversationLoadChanged: loadingChatId = ""
    function saveChatDraft(id, text) {
        const drafts = Object.assign({}, chatDrafts);
        if (text) drafts[id] = text;
        else delete drafts[id];
        chatDrafts = drafts;
    }
    readonly property bool hasTranscript: entries.count > 0
    property int pendingApprovals: 0

    // "Fix selected text" (SelectionFix.qml): its noted text, rewrite and replacing.
    readonly property SelectionFix selectionFix: SelectionFix { client: session }

    property int searchLimit: 20
    property string finder: ""  // the open finder: "files", "web", "calculate", or "" for none
    property var recentAnswers: []  // the Calculate page's answers copied this session, newest first
    // The start screen (nothing else open, no chat yet), where an instant command typed runs at once and an
    // answer shows as the user types (`matchStart`).
    readonly property bool onStartScreen: finder === "" && !showingTasks && !showingPictures && !showingSystem
        && !showingCalendar && !showingQuickSettings
        && reader.article === null && selectionFix.fixing === null && helpDraft === null && (chatParked || entries.count === 0)
    property int startSequence: 0
    property var startMatch: null  // what the start screen's text is ({text, command, answers, apps}), or null
    readonly property int startAnswerCount: 4
    readonly property int recentAnswerCount: 6
    property var searchSetup: null  // file and web role availability from the last health check
    property bool libraryReady: false  // the offline library is set up (from /health)
    property bool phonePaired: false  // a phone is paired and phone access is on (from /health)
    property bool photosReady: false  // photo search (Immich or Happy Bot's own) is set up (from /health)
    property bool skynetMode: false  // every action runs without asking (`skynet_mode`, from /health): SkynetBanner.qml
    property var photoHits: []  // Find a file's photos (`/photos/search`), their own group after the files
    // The offline library page shown instead of the matches (LibraryReader.qml `article`), or none.
    readonly property LibraryReader reader: LibraryReader { client: session }
    readonly property bool finding: finder.length > 0
    readonly property int webMinChars: 3  // WEB_MIN_CHARS: shorter text is not sent to the web search
    property var quickHits: []
    property var fileHits: []
    property var libraryHits: []  // the web finder's pages from the offline library
    property var recentHits: []
    property bool showingRecent: false
    property var webStartData: ({})
    property bool webStartLoading: false
    property string webStartProblem: ""
    property int webStartSequence: 0
    property var pendingSiteActions: []
    readonly property string webSiteSettings: JSON.stringify([ui.search_history, ui.web_pins, ui.web_hidden])
    onWebSiteSettingsChanged: {
        webStartData = {};
        if (finder === "web") loadWebStart();
    }
    readonly property var hits: Look.groupHits(showingRecent ? recentHits : quickHits.concat(libraryHits, fileHits, photoHits))
    property bool searching: false
    property string searchedText: ""
    property string searchError: ""
    property string searchErrorCode: ""
    property int searchSequence: 0
    property double searchClearRevision: 0
    property double conversationClearRevision: 0
    signal searchReset()

    // The in-flight /ask request and how much of its response was parsed.
    property var activeStream: null

    visible: false

    Component.onCompleted: {
        // A newly opened applet has no local results from before its own lifetime.
        session.searchClearRevision = Date.now() / 1000;
        session.conversationClearRevision = session.searchClearRevision;
        if (autoConnect) {
            refreshStatus();
            refreshHistory();
        }
    }

    Timer {
        interval: 12000
        repeat: true
        running: session.autoConnect
        onTriggered: session.refreshStatus()
    }

    function setStatus(status, summary, detail = "") {
        if (summary !== session.statusText || detail !== session.activityDetail)
            session.activitySince = Date.now();
        session.activityDetail = detail;
        session.status = status;
        session.statusText = summary;
    }

    function appendEntry(kind, text, stage, callId, detail, canRemember, approvalId) {
        session.entries.append({
            kind: kind, text: text || "", stage: stage || "", callId: callId || "",
            approvalId: approvalId || "", detail: detail || "", canRemember: canRemember === true,
            started: Date.now(), progress: "", card: ""
        });
    }

    /** Index of the newest entry whose `role` equals `value`, or -1. */
    function findEntry(role, value) {
        for (let index = session.entries.count - 1; index >= 0; index--) {
            if (value && session.entries.get(index)[role] === value) {
                return index;
            }
        }
        return -1;
    }

    /** Records a tool result. An approval card keeps the user's answer as its outcome. */
    function setEntryStage(callId, stage, card, resultText) {
        const index = findEntry("callId", callId);
        if (index >= 0 && session.entries.get(index).kind === "tool") {
            session.entries.setProperty(index, "stage", stage);
            session.entries.setProperty(index, "detail", resultText || "");
            if (card) {
                session.entries.setProperty(index, "card", JSON.stringify(card));
            }
        }
    }

    /**
     * Restarts Happy Bot's own chat engine from the "got stuck" card at `index`; the card's stage follows it.
     * The daemon answers once the engine answers again, which can take half a minute.
     */
    function restartLocalEngine(index) {
        const card = () => index < session.entries.count && session.entries.get(index).kind === "restart";
        if (!card()) return;
        session.entries.setProperty(index, "stage", "restarting");
        request("POST", "/models/local-engine/restart", {}, function(data) {
            if (card()) session.entries.setProperty(index, "stage", "restarted");
        }, function(data) {
            if (!card()) return;
            session.entries.setProperty(index, "progress", data.error || Messages.i18n("The local model could not be restarted."));
            session.entries.setProperty(index, "stage", "failed");
        });
    }

    /** Sends the user's decision on a waiting action: "allow" or "deny". */
    function answerApproval(approvalId, decision, remember) {
        request("POST", "/approve", { id: approvalId, decision: decision, remember: remember === true },
            function(data) {}, function(data) {
                session.appendEntry("error", data.error || Messages.i18n("The answer could not be delivered"));
            });
    }

    DaemonClient {
        id: client
    }

    function request(method, path, payload, onSuccess, onFailure) {
        client.request(method, path, payload, onSuccess, onFailure);
    }

    /** `done` gets the picture code with which the paired phone opens this chat, or {error}. */
    function carryToPhone(id, done) {
        request("GET", "/phones/chat?id=" + encodeURIComponent(id), null, done,
                data => done({error: data?.error || Messages.i18n("Could not make a code for your phone.")}));
    }
    function refreshStatus() {
        if (session.busy) {
            return;
        }
        const previousUi = session.ui;
        request("GET", "/health", null, function(data) {
            session.searchSetup = data.setup || null;
            session.needsSetup = !(data.setup && data.setup.model);
            session.models = data.models || [];
            if (data.ui && session.ui === previousUi && JSON.stringify(data.ui) !== JSON.stringify(session.ui)) {
                session.ui = data.ui;
            }
            if (JSON.stringify(data.missing || []) !== JSON.stringify(session.missing)) session.missing = data.missing || [];
            session.uiLoaded = true;
            session.voiceEnabled = !!(data.voice && data.voice.enabled);
            session.libraryReady = data.library === true;
            session.photosReady = data.photos === true;
            session.phonePaired = data.phones === true;
            session.skynetMode = data.skynet === true;
            if (session.chatModel && !session.models.some(item => item.name === session.chatModel)) {
                session.chatModel = "";
            }
            if (!session.contextUsage) session.refreshContextUsage();
            if (!session.busy) session.setStatus("idle", Messages.i18n("Ready"));
        }, function(data) {
            if (!session.busy) session.setStatus("offline", data.error || Messages.i18n("The assistant is not running"));
        });
    }

    function clearSearch() {
        session.startSequence++;
        session.startMatch = null;
        session.searchReset();
        session.searchSequence += 1;
        session.libraryHits = [];
        session.showingRecent = false;
        session.recentHits = [];
        session.quickHits = [];
        session.fileHits = [];
        session.photoHits = [];
        session.searching = false;
        session.searchedText = "";
        session.searchError = "";
        session.searchErrorCode = "";
    }

    /** A clear from Settings reaches every open app and panel through the activity stream. */
    function applyHistoryClears(data) {
        const search = Number(data.search_clear_revision || 0);
        const chats = Number(data.conversation_clear_revision || 0);
        const searchCleared = search > session.searchClearRevision;
        const chatsCleared = chats > session.conversationClearRevision;
        if (!searchCleared && !chatsCleared) return false;
        if (searchCleared) {
            session.searchClearRevision = search;
            session.webStartSequence++;
            session.webStartData = {};
            session.webStartLoading = false;
        }
        if (chatsCleared) {
            ++session.stageRevision;
            session.checkingFiles = false;
            session.stagedByChat = {};
            session.sentFiles = [];
            session.sentDraft = "";
            session.attachmentError = "";
            session.chatDrafts = {};
            session.conversationClearRevision = chats;
        }
        session.clearSearch();  // the quick results and recent chips can both include chats
        if (chatsCleared && session.conversationCreatedAt <= chats) {
            // The daemon has already cancelled the forgotten turn. Detach its reply
            // before aborting so a final text delta cannot restore the transcript.
            const xhr = session.activeStream;
            session.activeStream = null;
            if (xhr) xhr.abort();
            session.busy = false;
            session.pendingApprovals = 0;
            session.resetTranscript();
            session.refreshStatus();
        }
        if (chatsCleared) {
            session.history = [];
            session.refreshHistory();
        }
        return true;
    }

    /** The empty bar's suggestions (`/quick/recent`); a search started meanwhile wins. */
    function showRecent() {
        if (session.finder === "web") {
            loadWebStart();
            return;
        }
        if (session.finder === "calculate") {
            session.searchSequence += 1;
            session.recentHits = session.recentAnswers;
            session.showingRecent = session.recentAnswers.length > 0;
            return;
        }
        session.searchSequence += 1;
        const sequence = session.searchSequence;
        request("GET", "/quick/recent", null, function(data) {
            if (sequence === session.searchSequence) {
                session.recentHits = data.results || [];
                session.showingRecent = session.recentHits.length > 0;
            }
        }, function(data) {});
    }

    function removeRecent(hit) {
        const website = hit.action?.type === "visited";
        const target = website ? hit.action.target : hit.location;
        request("POST", "/quick/recent/remove", { kind: website ? "website" : "file", target }, () => {
            session.recentHits = session.recentHits.filter(item => website
                ? item.action?.type !== "visited" || item.action.target !== target : item.location !== target);
            session.quickHits = session.quickHits.filter(item => item.action?.type !== "visited" || item.action.target !== target);
            if (session.showingRecent)
                session.showRecent();
            else if (session.searchedText)
                session.search(session.searchedText);
        }, data => {
            session.searchError = data.error || Messages.i18n("Could not remove the recent entry.");
        });
    }

    function loadWebStart() {
        const sequence = ++session.webStartSequence;
        session.webStartLoading = true;
        session.webStartProblem = "";
        request("GET", "/web/start", null, function(data) {
            if (sequence !== session.webStartSequence) return;
            session.webStartData = data;
            session.webStartLoading = false;
        }, function(data) {
            if (sequence !== session.webStartSequence) return;
            session.webStartLoading = false;
            session.webStartProblem = data.error || Messages.i18n("Could not load your sites and searches.");
        });
    }

    function rememberWebSearch(query) {
        if (session.finder !== "web" || !query.trim()) return;
        request("POST", "/web/search/remember", {
            query: query.trim(), revision: session.webStartData.search_clear_revision ?? session.searchClearRevision
        }, function() {}, function() {});
    }

    function changeWebSite(location, action) {
        session.pendingSiteActions = session.pendingSiteActions.concat([{ url: location, action }]);
        if (session.pendingSiteActions.length === 1) saveNextSite();
    }

    function saveNextSite() {
        const revision = session.searchClearRevision;
        const settingsAtSave = session.webSiteSettings;
        function next() {
            session.pendingSiteActions = session.pendingSiteActions.slice(1);
            if (session.pendingSiteActions.length) saveNextSite();
        }
        request("POST", "/web/site", session.pendingSiteActions[0], function(data) {
            if (revision === session.searchClearRevision && settingsAtSave === session.webSiteSettings) {
                session.webStartSequence++;
                session.webStartLoading = false;
                session.webStartProblem = "";
                session.webStartData = data;
            } else if (session.finder === "web") {
                loadWebStart();
            }
            next();
        }, function(data) {
            session.webStartProblem = data.error || Messages.i18n("Could not save this site preference.");
            next();
        });
    }

    /** What an application result's menu offers (`{update, uninstall, autostart, ...}`), or null. */
    function appInfo(path, onInfo) {
        request("GET", "/quick/app?path=" + encodeURIComponent(path), null, onInfo, function(data) { onInfo(null); });
    }

    /** One of an application's menu actions: "update", "uninstall", "autostart_on" or "autostart_off". */
    function appAction(path, action) {
        request("POST", "/quick/app", { path: path, action: action }, function(data) {}, function(data) {
            session.appendEntry("error", data.error || Messages.i18n("That did not work"));
        });
    }

    /** Leaves any finder and shows the text noted by the "Fix selected text" shortcut (`selectionFix`);
     *  `fresh` (Home's button) reads the selection now instead. */
    function startFixing(fresh) {
        stopFinding();
        selectionFix.start(fresh);
    }

    /** Opens a finder ("files" or "web"): typing now searches there, until `stopFinding`; until then,
     *  recent items. */
    function startFinding(kind) {
        clearSearch();
        session.finder = kind;
        if (kind === "web") session.webStartData = {};
        showRecent();
    }

    /** What the start screen's text is (`/quick?scope=start`): `done({command, answers, apps})` with the
     *  instant command ("timer 10m", or null), what the Calculate page would show for it (an answer,
     *  characters; at most `startAnswerCount`) and matching applications, as "Find a file" lists them. Also
     *  kept in `startMatch` ({text, command, answers, apps}) for the welcome. */
    function matchStart(text, done) {
        const typed = String(text || "").trim();
        const sequence = ++session.startSequence;
        const none = { command: null, answers: [], apps: [] };
        if (!typed) {
            session.startMatch = null;
            if (done) done(none);
            return;
        }
        request("GET", "/quick?scope=start&q=" + encodeURIComponent(typed), null, function(data) {
            const results = data.results || [];
            if (session.startSequence !== sequence) return;
            const found = { command: results.find(hit => hit.action?.type === "command") || null,
                            answers: results.filter(hit => ["copy", "character"].indexOf(hit.action?.type) >= 0)
                                .slice(0, session.startAnswerCount),
                            apps: results.filter(hit => hit.action?.type === "launch") };
            session.startMatch = found.command || found.answers.length || found.apps.length
                ? Object.assign({ text: typed }, found) : null;
            if (done) done(found);
        }, function(data) {
            if (session.startSequence !== sequence) return;
            session.startMatch = null;
            if (done) done(none);
        });
    }

    /** The start screen's "System info": live readings and programs, until `closeSystemInfo`. */
    function showSystemInfo() {
        stopFinding();
        session.showingSystem = true;
    }

    function showTasks() {
        stopFinding();
        session.showingTasks = true;
    }

    /** The start screen's quick settings (QuickSettings.qml), until `stopFinding`. */
    function showQuickSettings() {
        stopFinding();
        session.showingQuickSettings = true;
    }

    /** The start screen's date and time page (CalendarView.qml), until `stopFinding`. */
    function showCalendar() {
        stopFinding();
        session.showingCalendar = true;
    }

    // "Make a picture": a new session from the start screen, or a saved one from Conversations (`sessionId`).
    function showPictures(sessionId) {
        stopFinding();
        session.pictureSession = sessionId || "";
        session.showingPictures = true;
    }

    function closeSystemInfo() {
        session.showingSystem = false;
    }

    function stopFinding() {
        session.showingTasks = false;
        session.showingCalendar = false;
        session.showingQuickSettings = false;
        session.showingPictures = false;
        session.showingSystem = false;
        session.finder = "";
        reader.close();
        clearSearch();
    }

    /** Whether a hit belongs in the web finder: a bookmark, a visited website or a web page. */
    function webHit(hit) {
        return hit.source === "web" || (hit.kind === "quick" && ["bookmark", "visited"].indexOf(hit.action.type) >= 0);
    }

    /** Looks up `text`: quick results and files (the panel bar, "Find a file"; there also documents
     *  matching by content), or in the web finder bookmarks, visited websites and web pages. */
    function search(text) {
        const query = (text || "").trim();
        if (query.length === 0) {
            clearSearch();
            return;
        }
        session.searchSequence += 1;
        session.showingRecent = false;
        const sequence = session.searchSequence;
        const inFinder = session.finding;
        const web = session.finder === "web";
        const calculate = session.finder === "calculate";  // the Calculate page: answers and characters only
        // The web finder also looks in the offline library, whose pages are listed before the web's pages.
        const offline = web && session.libraryReady && query.length >= session.webMinChars;
        // Find a file also looks for documents by what they say; the two lists are merged as each arrives.
        const documents = inFinder && !web && !calculate && query.length >= 3;
        // Photos only when the text asks for them ("photos of the dog"): photo search always has a nearest match.
        const photos = documents && session.photosReady && Look.asksForPhotos(query);
        let pending = (offline ? 3 : calculate ? 1 : 2) + (documents ? 1 : 0) + (photos ? 1 : 0);
        session.photoHits = [];
        let byName = [];
        let byContent = [];
        function showFiles() {
            const named = new Set(byName.map(hit => hit.location));
            session.fileHits = byName.concat(byContent.filter(hit => !named.has(hit.location)));
        }
        session.searchedText = query;
        session.searching = true;
        session.libraryHits = [];
        function finished() {
            pending -= 1;
            if (pending === 0 && sequence === session.searchSequence) {
                session.searching = false;
            }
        }
        // "Find a file" leaves out answers, characters and instant commands, which the Calculate page and the
        // start screen have; the panel bar shows everything, as the launcher does.
        const scope = calculate ? "calculate" : session.finder === "files" ? "files" : "all";
        request("GET", "/quick?scope=" + scope + "&q=" + encodeURIComponent(query), null, function(data) {
            if (sequence === session.searchSequence) {
                session.quickHits = (data.results || []).filter(hit => !web || session.webHit(hit));
            }
            finished();
        }, function(data) {
            if (sequence === session.searchSequence) {
                session.quickHits = [];
            }
            finished();
        });
        if (offline) {
            // A problem with the offline library shows nothing here; the web's results (or problem) still show.
            request("GET", "/library/search?q=" + encodeURIComponent(query), null, function(data) {
                if (sequence === session.searchSequence) {
                    session.libraryHits = data.hits || [];
                }
                finished();
            }, function(data) {
                finished();
            });
        }
        if (calculate) {
            session.fileHits = [];
            return;
        }
        if (web && query.length < session.webMinChars) {
            session.fileHits = [];
            finished();
            return;
        }
        const path = web ? "/search/web?q=" : "/search?limit=" + session.searchLimit + "&q=";
        request("GET", path + encodeURIComponent(query), null, function(data) {
            if (sequence === session.searchSequence) {
                session.searchError = "";
                session.searchErrorCode = "";
                byName = data.hits || [];
                showFiles();
            }
            finished();
        }, function(data) {
            if (sequence === session.searchSequence) {
                byName = [];
                showFiles();
                session.searchError = inFinder ? data.error || Messages.i18n("Search failed") : "";
                session.searchErrorCode = inFinder ? data.code || "tool_failed" : "";
            }
            finished();
        });
        if (documents) {
            request("GET", "/search/documents?limit=" + session.searchLimit + "&q=" + encodeURIComponent(query), null,
                    function(data) {
                if (sequence === session.searchSequence) {
                    byContent = data.hits || [];
                    showFiles();
                }
                finished();
            }, function(data) {
                finished();  // the filename matches stand on their own
            });
        }
        if (photos) {
            request("GET", "/photos/search?limit=" + session.searchLimit + "&q=" + encodeURIComponent(query), null,
                    function(data) {
                if (sequence === session.searchSequence) session.photoHits = data.hits || [];
                finished();
            }, function(data) {
                finished();
            });
        }
    }

    /** Listens until the user pauses (`POST /voice/listen`) and calls `onText` with what was said;
     *  while listening, it stops instead and what was said so far is sent (see voice.py). Problems
     *  ("did not hear anything", the service failing) come back through `onProblem`. */
    function talk(onText, onProblem) {
        if (session.listening) {
            stopListening(false);
            return;
        }
        session.listening = true;
        request("POST", "/voice/listen", {}, function(data) {
            session.listening = false;
            if (data.text) {
                onText(data.text);
            }
        }, function(data) {
            session.listening = false;
            session.voiceProblem = data.error || Messages.i18n("Happy Bot could not listen.");
            voiceProblemShown.restart();
            onProblem(session.voiceProblem, data.code || "");
        });
    }

    Timer {
        id: voiceProblemShown
        interval: 5000
        onTriggered: session.voiceProblem = ""
    }

    /** Ends listening now; `discard` drops what was said instead of sending it. */
    function stopListening(discard) {
        request("POST", "/voice/stop", { discard: discard === true }, function(data) {}, function(data) {});
    }

    /** Carries out an action (`{type, target}`) through the daemon's `/quick/activate`, such as a file match's
     *  "show in the file manager" or "copy path"; a conversation is opened here instead. A failure becomes
     *  an error entry, and `onFailure` (optional) is called after it. */
    function activateQuick(hit, onFailure) {
        if (hit.action.type === "conversation") {
            openConversation(hit.action.target);
            return;
        }
        if (hit.action.type === "copy" || hit.action.type === "character") {
            // The Calculate page lists the answers and characters copied last (there or on the start screen),
            // newest first, once each.
            session.recentAnswers = [hit].concat(session.recentAnswers.filter(item => item.action.target !== hit.action.target))
                .slice(0, session.recentAnswerCount);
        }
        request("POST", "/quick/activate", { action: hit.action }, function(data) {}, function(data) {
            session.appendEntry("error", data.error || Messages.i18n("Could not open %1", hit.title));
            if (onFailure) {
                onFailure();
            }
        });
    }

    function openLocation(location) {
        request("POST", "/open", { location: location }, function(data) {}, function(data) {
            session.appendEntry("error", data.error || Messages.i18n("Could not open %1", location));
        });
    }

    function refreshHistory() {
        const revision = session.conversationClearRevision;
        request("GET", "/conversations", null, function(data) {
            if (session.conversationClearRevision === revision)
                session.history = data.conversations || [];
        }, function(data) {});
    }

    /** Redraws a saved conversation from its events, without network or side effects. */
    function replay(events) {
        session.entries.clear();
        events.forEach(event => applyEvent(event));
        for (let index = 0; index < session.entries.count; index++) {
            const stage = session.entries.get(index).stage;
            if (stage === "running") {
                session.entries.setProperty(index, "stage", "failed");
            } else if (stage === "waiting") {
                session.entries.setProperty(index, "stage", "cancelled");
            }
        }
        session.pendingApprovals = 0;
        setStatus("idle", Messages.i18n("Ready"));
    }

    /** Shows the chat `conversationId` (its saved events, replayed), leaving a finder, an article or fixing text
     *  first, so a chat picked in the sidebar during a search comes to the front; the open chat just shows again. */
    function openConversation(conversationId, loaded) {
        if (session.busy && conversationId !== session.conversationId) return;
        const load = ++session.conversationLoad;
        session.chatParked = false;
        dismissHelpDraft();
        selectionFix.stop();
        stopFinding();
        if (session.busy || conversationId === session.conversationId) {
            if (loaded) loaded();
            return;
        }
        const revision = session.conversationClearRevision;
        session.loadingChatId = conversationId;
        request("GET", "/conversation?id=" + encodeURIComponent(conversationId), null, function(data) {
            if (session.conversationLoad !== load) return;
            if (session.conversationClearRevision !== revision && !(data.created > session.conversationClearRevision)) return;
            session.loadingChatId = "";
            session.conversationTitle = data.title || "";
            session.conversationId = data.id;
            session.conversationCreatedAt = Number(data.created || 0);
            session.helpChat = false;
            session.helpWindow = null;
            session.chatModel = session.models.some(item => item.name === data.model) ? data.model : "";
            ++session.contextRevision;
            const sample = data.context_usage;
            const model = session.models.find(item => item.name === sample?.model);
            session.contextUsage = model && (model.context_window || null) === sample.capacity
                && (!session.chatModel || session.chatModel === model.name) ? sample : null;
            if (!session.contextUsage) session.refreshContextUsage();
            session.replay(data.events || []);
            if (loaded) loaded();
        }, function(data) {
            if (session.conversationLoad !== load || session.conversationClearRevision !== revision) return;
            session.loadingChatId = "";
            session.appendEntry("error", data.error || Messages.i18n("That conversation could not be opened"));
            session.refreshHistory();
        });
    }

    function deleteConversation(conversationId) {
        request("POST", "/conversations/delete", { id: conversationId }, function(data) {
            session.saveChatDraft(conversationId, "");
            ++session.stageRevision;
            session.checkingFiles = false;
            session.setStaged(conversationId, []);
            if (conversationId === session.conversationId) {
                session.newChat();
            }
            session.refreshHistory();
        }, function(data) {
            session.refreshHistory();
        });
    }

    /** Changes some of the shared look-and-feel settings; `then(ui)` gets them all back. */
    function saveUi(changes, then) {
        request("POST", "/ui", { changes: changes }, function(data) {
            session.ui = data.ui;
            if (then) {
                then(data.ui);
            }
        }, function(data) {});
    }

    /** Notes the application the user is in, for the next requests; called before the popup opens. */
    function captureApplication() {
        const lookup = ++session.applicationLookup;
        session.locatingApplication = true;
        request("GET", "/context/app", null, function(data) {
            if (lookup !== session.applicationLookup) return;
            session.helpWith = data.app || data.title
                ? { app: data.app, "class": data["class"], title: data.title, window: data.window || "" } : null;
            session.helpWithIcon = session.helpWith ? data.icon || "" : "";
            session.locatingApplication = false;
        }, function(data) {
            if (lookup !== session.applicationLookup) return;
            session.helpWith = null;
            session.helpWithIcon = "";
            session.locatingApplication = false;
        });
    }

    /** Open Help immediately. Ignore a late reply if the user already left this draft. */
    function captureForHelp() {
        if (session.capturing || session.busy) return;
        if (session.chatParked) resetTranscript();
        if (!session.helpChat || (session.helpWindow?.["class"]
                && session.helpWindow["class"] === session.helpWith?.["class"])) {
            session.helpWindow = session.helpWith;
        }
        if (!session.helpDraft) session.includeHelpScreenshot = true;
        session.helpChat = true;
        resetHelpEditor();
        session.helpDraft = { loading: true };
        const draft = session.helpDraft;
        const target = session.helpWindow;
        function finish(data) {
            if (session.helpDraft !== draft) return;
            session.helpDraft = {
                url: data.url || "", id: data.id || "", models: data.models || [], textModels: data.text_models || [],
                visionModels: data.vision_models || [],
                problem: data.url ? "" : data.reason === "disabled"
                    ? Messages.i18n("Screenshot sharing is turned off. Open Behaviour settings and choose which models may receive app details.")
                    : data.reason === "missing_spectacle" ? Messages.i18n("Install KDE Spectacle from your software manager, then choose Retake.")
                    : data.error || Messages.i18n("Couldn’t capture the screenshot. Bring the target window back into view and choose Retake. Allow screen capture if KDE asks.")
            };
        }
        request("POST", "/context/screenshot", { window: target?.window || "", desktop: !target, preview: true },
                finish, finish);
    }

    function resetHelpEditor() {
        session.helpAction = "";
        session.helpEditProblem = "";
    }

    function editHelp(action, coordinates) {
        const draft = session.helpDraft;
        if (!draft?.id || session.helpAction === "applying") return;
        session.helpAction = "applying";
        session.helpEditProblem = "";
        request("POST", "/context/screenshot/edit", { id: draft.id, action, coordinates },
            function(data) {
                if (session.helpDraft !== draft) return;
                session.resetHelpEditor();
                session.helpDraft = Object.assign({}, draft, { id: data.id, url: data.url, previous: draft,
                    cropped: draft.cropped || action === "crop" });
            }, function(data) {
                if (session.helpDraft !== draft) return;
                session.helpAction = "";
                session.helpEditProblem = data.error || Messages.i18n("Couldn’t update the screenshot.");
            });
    }

    function dismissHelpDraft() {
        if (!session.helpDraft) return;
        session.helpDraft = null;
        resetHelpEditor();
        if (!session.hasTranscript) {
            session.helpWindow = null;
            session.helpChat = false;
        }
    }

    function newChat() {
        selectionFix.stop();
        session.showingSystem = false;
        session.showingCalendar = false;
        session.showingQuickSettings = false;
        session.showingTasks = false;
        session.showingPictures = false;
        if (session.busy) {
            cancel(true);
        }
        resetTranscript();
        refreshStatus();
    }

    function resetTranscript() {
        ++session.conversationLoad;
        session.chatParked = false;
        session.contextUsage = null;
        session.conversationTitle = "";
        session.conversationId = "";
        session.conversationCreatedAt = 0;
        session.chatModel = "";
        session.helpDraft = null;
        session.helpWindow = null;
        session.helpChat = false;
        resetHelpEditor();
        session.entries.clear();
        session.refreshContextUsage();
    }

    function messageFits(text) {
        // Rust counts Unicode scalars. A supplementary character occupies
        // two UTF-16 units in the composer.
        return text.length <= 20000 || (text.length <= 40000
            && text.replace(/[\uD800-\uDBFF][\uDC00-\uDFFF]/g, ".").length <= 20000)
    }

    /** Sends one request to the assistant. Returns false if it was not sent. */
    function ask(message) {
        let text = (message || "").trim();
        if (!text || session.checkingFiles || session.incompatibleImage || session.busy || session.helpPending || session.loadingChatId) {
            return false;
        }
        if (!messageFits(text)) {
            session.messageError = Messages.i18n("Messages can contain up to 20,000 characters. Shorten this message or split it into parts.")
            return false
        }
        session.messageError = ""
        session.sentFiles = session.staged.slice()
        session.sentKey = session.stagingKey
        session.sentDraft = text
        session.attachmentError = ""
        if (session.chatParked) {
            const model = session.chatModel;
            resetTranscript();
            session.chatModel = model;
        }
        session.saveChatDraft(session.conversationId, "");
        ++session.conversationLoad;
        session.showingTasks = false;
        session.showingPictures = false;
        session.showingSystem = false;  // the answer must show, not System info
        session.showingCalendar = false;
        session.showingQuickSettings = false;
        ++session.contextRevision;
        session.busy = true;
        if (!session.conversationId) session.conversationCreatedAt = Date.now() / 1000;
        session.activityModel = "";
        session.toolActivity = "";
        setStatus("thinking", Messages.i18n("Preparing"), Messages.i18n("Sending your request to Happy Bot."));
        appendEntry("user", text);
        const body = { message: text, conversation_id: session.conversationId, model: session.chatModel,
                       attachments: session.sentFiles.map(item => item.path),
                       attachment_digests: session.sentFiles.map(item => item.digest),
                       buttons: true, about_window: session.helpChat ? session.helpWindow : session.helpWith };
        if (session.helpChat) {
            body.full_context = true;
            body.include_screenshot = !!session.helpDraft?.id && session.helpScreenshotShareable && session.includeHelpScreenshot;
            body.screenshot_id = body.include_screenshot ? session.helpDraft.id : "";
            body.cropped_screenshot = session.helpDraft?.cropped === true;
            body.walkthrough = true;  // Help chats always answer one step at a time
        }
        session.helpDraft = null;
        resetHelpEditor();
        startStream(body)
        return true
    }

    // Keep capture, attachment and turn creation independent of transport.
    function startStream(body) {
        const stream = client.ask(body, event => {
            if (session.activeStream === stream) session.applyEvent(event)
        }, () => {
            if (session.activeStream === stream) session.finishStream()
        }, error => {
            if (session.activeStream !== stream) return
            session.applyEvent({type: "error", message: error.error})
            session.finishStream()
        })
        session.activeStream = stream
    }

    function finishStream() {
        session.activeStream = null;
        session.busy = false;
        session.pendingApprovals = 0;
        for (let index = 0; index < session.entries.count; index++) {
            const stage = session.entries.get(index).stage;
            if (stage === "running") {
                session.entries.setProperty(index, "stage", "failed");
            } else if (stage === "waiting") {
                session.entries.setProperty(index, "stage", "cancelled");
            }
        }
        refreshStatus();
        refreshHistory();
    }

    function toolLabel(name) {
        return name.replace("__", ": ").replace(/_/g, " ");
    }

    function compactToolActivity(event) {
        switch (event.name) {
        case "get_volume": return Messages.i18n("Checking volume");
        case "current_time": return Messages.i18n("Checking time");
        case "list_mail": return Messages.i18n("Searching mail");
        case "read_mail": return Messages.i18n("Reading mail");
        case "clipboard_text": return Messages.i18n("Reading clipboard");
        case "find_files": return Messages.i18n("Searching files");
        case "search_project": return Messages.i18n("Searching project");
        case "research_web": return Messages.i18n("Researching web");
        case "read_page":
        case "read_web_page": return Messages.i18n("Reading page");
        case "agenda": return Messages.i18n("Checking calendar");
        case "launch_application": return Messages.i18n("Opening app");
        case "run_command":
        case "run_in_terminal": return Messages.i18n("Running command");
        case "read_text_file": return Messages.i18n("Reading file");
        case "list_todos": return Messages.i18n("Checking tasks");
        case "add_todo": return Messages.i18n("Adding task");
        case "calculate": return Messages.i18n("Calculating");
        case "delegate_to_model": return Messages.i18n("Switching model");
        }
        if ((event.summary || "").startsWith("Searched the web")) return Messages.i18n("Searching web");
        if ((event.summary || "").startsWith("Searched your files")) return Messages.i18n("Searching files");
        if (/(^|__)read_pdf$/.test(event.name)) return Messages.i18n("Reading PDF");
        return Messages.i18n("Using tool");
    }

    function applyEvent(event) {
        const last = session.entries.count - 1;
        switch (event.type) {
        case "user":
            appendEntry("user", event.text);
            break;
        case "start":
            session.activityModel = event.model || "";
            setStatus("thinking", Messages.i18n("Waiting"), Messages.i18n("Waiting for %1 to respond.", session.activityModel));
            if (event.title) session.conversationTitle = event.title;
            session.conversationId = event.conversation_id;
            session.conversationCreatedAt = Number(event.created || session.conversationCreatedAt);
            (event.warnings || []).forEach(warning => session.appendEntry("notice", warning));
            break;
        case "context_usage":
            session.contextUsage = event;
            break;
        case "thinking":
            if (session.statusText === Messages.i18n("Processing"))
                setStatus("thinking", Messages.i18n("Reviewing result"), Messages.i18n("%1 is working with the tool result.", session.activityModel));
            else
                setStatus("thinking", Messages.i18n("Deciding"), Messages.i18n("%1 is working out its next step.", session.activityModel));
            break;
        case "text_delta":
            setStatus("thinking", Messages.i18n("Answering"), Messages.i18n("%1 is writing the reply.", session.activityModel));
            if (last >= 0 && session.entries.get(last).kind === "assistant") {
                session.entries.setProperty(last, "text", session.entries.get(last).text + event.text);
            } else {
                appendEntry("assistant", event.text);
            }
            break;
        case "tool_call":
            session.toolActivity = compactToolActivity(event);
            session.toolDetail = Messages.i18n("Tool: %1", toolLabel(event.name));
            setStatus("thinking", session.toolActivity, session.toolDetail);
            appendEntry("tool", event.summary && event.summary !== event.name
                ? event.summary : toolLabel(event.name), "running", event.id);
            break;
        case "tool_progress": {
            const step = findEntry("callId", event.id);
            if (step >= 0) {
                if (event.text) session.activityDetail = event.text;
                session.entries.setProperty(step, "progress", event.text || "");
            }
            break;
        }
        case "tool_result":
            setStatus("thinking", Messages.i18n("Processing"), Messages.i18n("Received the result from %1.", toolLabel(event.name || "")));
            setEntryStage(event.id, event.ok ? "ok" : "failed", event.card || null,
                event.show_text === true ? event.text : "");
            break;
        case "approval_required": {
            setStatus("thinking", Messages.i18n("Needs approval"), event.summary || Messages.i18n("Waiting for your decision."));
            session.pendingApprovals += 1;
            const step = findEntry("callId", event.call_id);
            if (step >= 0) {
                session.entries.set(step, {
                    kind: "approval", text: event.summary, stage: "waiting", approvalId: event.id,
                    detail: event.detail || "", canRemember: event.can_remember === true
                });
            } else {
                appendEntry("approval", event.summary, "waiting", event.call_id, event.detail, event.can_remember, event.id);
            }
            break;
        }
        case "approval_resolved": {
            session.pendingApprovals = Math.max(0, session.pendingApprovals - 1);
            const card = findEntry("approvalId", event.id);
            if (card >= 0) {
                if (event.decision === "allow") {
                    session.entries.set(card, { kind: "tool", stage: "running", started: Date.now(), progress: "" });
                } else {
                    session.entries.setProperty(card, "stage", event.decision);
                }
            }
            if (event.decision === "allow")
                setStatus("thinking", session.toolActivity, session.toolDetail);
            else
                setStatus("thinking", Messages.i18n("Processing"), Messages.i18n("Handling your decision."));
            break;
        }
        case "done": {
            if (session.activeStream && session.sentDraft) {
                session.setStaged(session.sentKey, []);
                session.sentDraft = "";
                session.sentFiles = [];
            }
            // The daemon's record of what was not done, shown after the
            // answer so it cannot be talked over by the model's own account.
            const reasons = { failed: Messages.i18n("failed"), declined: Messages.i18n("you declined"), not_run: Messages.i18n("not run") };
            (event.actions || []).filter(action => action.outcome !== "done").forEach(action =>
                appendEntry("notice", Messages.i18n("Not done: %1 (%2)", action.summary, reasons[action.outcome] || action.outcome)));
            const tokens = event.usage ? event.usage.input_tokens + event.usage.output_tokens : 0;
            if (event.model && tokens > 0) {
                appendEntry("notice", event.cost > 0
                    ? Messages.i18n("%1 · %2 tokens · %3", event.model, Number(tokens).toLocaleString(Qt.locale(), "f", 0), event.cost.toFixed(4))
                    : Messages.i18n("%1 · %2 tokens", event.model, Number(tokens).toLocaleString(Qt.locale(), "f", 0)));
            }
            if (event.incomplete === true) {
                appendEntry("notice", event.message || Messages.i18n("The reply is incomplete."));
            } else if (event.stop === "cancelled") {
                if (event.unconfirmed_call_id) {
                    setEntryStage(event.unconfirmed_call_id, "cancelled", null, event.message);
                }
                appendEntry("notice", event.message || Messages.i18n("Stopped"));
            } else if (event.stop === "step_limit") {
                appendEntry("notice", Messages.i18n("Stopped after too many steps. Ask again to continue."));
            }
            break;
        }
        case "notice":
            if (event.next_model) {
                session.activityModel = event.next_model;
                setStatus("thinking", Messages.i18n("Switching model"), Messages.i18n("Passing your request to %1.", event.next_model));
            }
            appendEntry("notice", event.message || "");
            break;
        case "error":
            if (session.activeStream) session.restoreFailedRequest();
            // An error the user fixes in settings gets a button that opens them; Happy Bot's own model that got
            // stuck, one that restarts it (restartLocalEngine).
            if (event.code === "local_engine_stuck") {
                appendEntry("restart", event.message || Messages.i18n("The local model got stuck."), "", "", event.detail || "");
                break;
            }
            appendEntry(event.code === "not_configured" ? "setup" : "error", event.message || Messages.i18n("Request failed"));
            break;
        }
    }

    function cancel(detach) {
        const xhr = session.activeStream;
        if (!xhr) {
            return;
        }
        // A tool may already be committing a change. Stay subscribed for
        // the receipt unless the user is leaving this conversation.
        if (!detach && session.conversationId && findEntry("stage", "running") >= 0) {
            setStatus("thinking", Messages.i18n("Stopping"), Messages.i18n("Checking the result of the current action."));
            request("POST", "/cancel", { conversation_id: session.conversationId }, () => {}, data => {
                if (session.activeStream === xhr)
                    appendEntry("error", data.error || Messages.i18n("Could not stop the current action."));
            });
            return;
        }
        session.restoreFailedRequest();
        session.activeStream = null;
        xhr.abort();
        if (session.conversationId) {
            request("POST", "/cancel", { conversation_id: session.conversationId }, function(data) {}, function(data) {});
        }
        appendEntry("notice", Messages.i18n("Stopped"));
        finishStream();
    }
}
