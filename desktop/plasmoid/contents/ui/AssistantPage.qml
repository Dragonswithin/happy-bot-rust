// SPDX-License-Identifier: MIT
// The same content and keyboard controller live inside either Wayland host.
pragma ComponentBehavior: Bound
import QtQuick
import "HappyBot/Bridge" as Bridge
import "barInput.js" as BarInput
import "localPaths.js" as LocalPaths

ResultsView {
    id: page
    property string clientName: "app"
    property bool shown: visible && !!Window.window?.visible
    property bool opening: false
    readonly property bool settingsVisible: settings.item?.visible ?? false
    // A parked chat or a hidden task editor can still have unsent work.
    // Protect a visible page from before the first keystroke.
    readonly property bool holdsUpdate: shown || settingsVisible || firstRunWizardOpen
        || inputText.length > 0 || hasPageDraft || helpVisible || fixVisible
        || session.busy || session.listening || session.checkingFiles
        || Object.keys(session.chatDrafts).length > 0 || Object.keys(session.stagedByChat).length > 0
    readonly property Bridge.UpdateGuard updateGuard: Bridge.UpdateGuard { needed: page.holdsUpdate }
    enabled: !updateGuard.blocked
    readonly property alias settingsWindow: settings.item
    readonly property bool explicitAsk: picker.explicitAsk
    selectedIndex: picker.index
    property var sent: []
    property int recall: 0
    property int revision: 0
    signal activatedResult()
    signal revealRequested()
    /** Opening a result failed; `message` says why (the panel bar shows it in the popup). */
    signal activationFailed(string message)
    readonly property bool canSearch: session.finding || (session.onStartScreen
        && !firstRunVisible && !firstRunWizardOpen && !session.staged.length && !session.checkingFiles)
    useRobotMascot: session.ui.robot_mascot !== false
    widthInGridUnits: session.ui.popup_width || 30
    heightInGridUnits: session.ui.popup_height || 26
    fieldAtBottom: true

    readonly property Bridge.Presentation presentation: Bridge.Presentation {}
    ChatViewReporter { session: page.session; client: page.clientName; open: page.shown }

    // The composer is reparented from its Home tile into the result bar.
    // Qt drops focus on that transition even though it is the same field.
    onHomeFieldChanged: if (shown && !firstRunWizardOpen && (homeField || filesVisible || conversationVisible))
        Qt.callLater(takeFocus)
    onShownChanged: {
        if (shown) {
            if (session.autoConnect) {
                session.refreshStatus()
                session.refreshHistory()
            }
            prepareOpen(Date.now())
            Qt.callLater(takeFocus)
        } else {
            rememberInput()
            popupHidden()
        }
    }
    function takeFocus() {
        if (visible && !firstRunVisible && !firstRunWizardOpen && !settingsVisible
            && (conversationVisible || filesVisible || fixVisible)) focusInput(false)
    }
    SearchSelection {
        id: picker
        session: page.session
        query: page.query
        active: page.canSearch && page.shown
        onActivate: hit => page.activate(hit)
        onAsk: text => page.ask(text)
        onRecall: delta => {
            if (!page.sent.length) return
            page.recall = Math.max(0, Math.min(page.sent.length, page.recall + delta))
            page.setInput(page.sent[page.recall] || "")
        }
    }
    Connections {
        target: page.session
        function onRecoverDraft(message) {
            if (!page.inputText) page.setInput(message)
        }
        function onPendingApprovalsChanged() {
            if (page.session.pendingApprovals > 0 && page.shown && page.session.chatParked) {
                page.session.stopFinding()
                page.resumeChat(page.session.conversationId)
            }
        }
        function onStagedChanged() {
            if (page.session.staged.length) {
                picker.reset()
                page.session.clearSearch()
            }
        }
        function onStatusChanged() {
            if (page.session.status === "idle" && page.shown && !page.firstRunWizardOpen)
                Qt.callLater(page.takeFocus)
        }
    }
    // The reference Home panel stays attached to the field for commands,
    // answers and application names. Other text uses the shared search rules.
    Timer {
        id: homeDelay
        interval: 200
        onTriggered: page.matchHome(false)
    }
    function matchHome(accept) {
        homeDelay.stop()
        const text = query
        const seq = revision
        if (!text || !canSearch || !shown || !session.onStartScreen) return
        if (BarInput.isWebAddress(text)) {
            if (accept) openWeb(text)
            return
        }
        session.matchStart(text, found => {
            if (seq !== page.revision || text !== page.query || !page.shown
                || !page.canSearch || !page.session.onStartScreen) return
            if (found.command || found.answers.length || found.apps.length) {
                if (!accept) return
                if (found.command) page.activate(found.command)
                else if (found.answers.length) {
                    picker.reset()
                    page.session.startFinding("calculate")
                    page.session.search(text)
                    page.focusInput(true)
                } else page.activate(found.apps[0])
            } else if (accept) picker.accept(text)
            else page.session.search(text)
        })
    }
    onQueryEdited: text => {
        ++revision
        homeDelay.stop()
        session.startSequence++
        session.startMatch = null
        if (session.reader.article && text.trim()) session.reader.close()
        if (text.trim() && canSearch && shown && homeField && session.onStartScreen) {
            picker.reset()
            homeDelay.restart()
        } else picker.edited(text)
    }
    onSelectionMove: delta => {
        if (homeField && session.startMatch && query) {
            homeDelay.stop()
            session.search(query)
            return
        }
        picker.move(delta)
    }
    onCompleteRequested: {
        const item = session.hits[Math.max(0, selectedIndex)]
        if (item) setInput(item.title)
    }
    onAccepted: text => {
        if (fixVisible) {
            if (text) { session.selectionFix.rewrite("", text); clearInput() }
            return
        }
        if (!canSearch) { ask(text); return }
        if (session.onStartScreen && !picker.explicitAsk && BarInput.isWebAddress(text)) {
            openWeb(text)
            return
        }
        if (opening) return
        if (homeField && text && session.onStartScreen && !picker.explicitAsk) matchHome(true)
        else picker.accept(text)
    }
    function openWeb(text) {
        picker.reset()
        session.startFinding("web")
        setInput(text)
        session.search(text)
        focusInput(true)
    }
    onAskRequested: text => ask(text)
    onInputTextChanged: if (session?.messageError) session.messageError = ""
    function ask(text) {
        if (!text || session.busy || session.loadingChatId) return
        picker.reset()
        if (session.needsSetup) { openSetup("chat"); return }
        if (session.finding) {
            const kind = session.finder
            session.rememberWebSearch(text)
            session.stopFinding()
            text = (kind === "web" ? qsTr("Search the web for: ") :
                    kind === "calculate" ? qsTr("Work this out: ") : qsTr("Find the file: ")) + text
        }
        const message = BarInput.request(BarInput.parse(text))
        // Panel and speech requests may arrive before the composer has text.
        if (!session.messageFits(message) && !inputText) setInput(text)
        if (session.ask(message)) {
            sent = sent.concat([text]).slice(-50)
            recall = sent.length
            session.stopFinding()
            clearInput()
            focusInput(true)
        }
    }
    // The microphone and the Talk shortcut: listen, then send what was said at once, as the original
    // does (the maintainer's choice there); a busy chat keeps it in the field.
    onTalkRequested: session.talk(text => {
        if (session.busy) { setInput(text); focusInput(true) }
        else ask(text)
    }, () => focusInput(true))
    // A link in an answer may lead to a file. The daemon opens files by their path.
    onHitActivated: link => activate({ location: LocalPaths.path(link) || link })
    onResultActivated: hit => activate(hit)
    function activate(hit) {
        if (!hit || opening) return
        session.rememberWebSearch(session.searchedText)
        if (hit.source === "library") { session.reader.open(hit.location, hit.title, hit.archive); return }
        if (hit.action?.type === "conversation") { resumeChat(hit.action.target); return }
        if (["character", "copy"].includes(hit.action?.type)) {
            session.activateQuick(hit)
            return
        }
        const link = ["bookmark", "visited"].includes(hit.action?.type) ? hit.action.target : hit.immich_url || hit.location
        const web = /^https?:\/\//i.test(link || "")
        const quick = hit.kind === "quick" && !web
        const request = quick ? {action: hit.action} : { location: link, id: hit.id || null }
        const seq = revision
        opening = true
        session.request("POST", quick ? "/quick/activate" : "/open", request, () => {
            page.opening = false
            if (seq !== page.revision) return
            // A browser that opens a tab in an existing window may not take the focus: ask KWin to bring
            // it forward while Happy Bot still has it, as the original does.
            if (web) {
                browserHandoff.scheme = link.substring(0, link.indexOf(":")).toLowerCase()
                browserHandoff.restart()
            }
            page.clearInput()
            page.session.clearSearch()
            page.activatedResult()
        }, error => {
            page.opening = false
            if (seq !== page.revision) return
            page.session.searchError = error.error || qsTr("Could not open this result.")
            page.session.searchErrorCode = error.code || "failed"
            page.activationFailed(page.session.searchError)
            page.focusInput(true)
        })
    }
    onFileActionRequested: (hit, action) => {
        if (action === "copy") presentation.copyText(hit.location)
        else if (action === "ask") {
            picker.reset()
            session.stopFinding()
            setInput(qsTr("About %1: ").arg(hit.location))
            focusInput(true)
        } else {
            session.activateQuick({action: {type: action, target: hit.location}})
            if (action === "reveal") closeRequested()  // the file manager comes forward, as in the original
        }
    }
    // Clearing history in Settings also forgets the requests Up and Down recall, and refreshes an open
    // finder's recent items, as the original does.
    Connections {
        target: page.session
        function onSearchClearRevisionChanged() {
            page.sent = []
            page.recall = 0
            if (page.shown && page.session.finding && !page.session.reader.article && !page.inputText.trim())
                page.session.showRecent()
        }
    }
    Timer {
        id: browserHandoff
        property string scheme
        interval: 250
        onTriggered: page.session.request("POST", "/open/browser-focus", {scheme: scheme}, () => {}, () => {})
    }
    Shortcut {
        sequence: "Ctrl+L"
        enabled: page.shown
        onActivated: {
            page.session.refreshStatus()
            if (page.fieldTucked) page.session.startFinding("files")
            page.focusInput(true)
        }
    }
    onSettingsRequested: {
        settings.active = true
        if (settings.item) settings.item.open()
    }
    Loader {
        id: settings
        active: false
        sourceComponent: SettingsWindow {
            session: page.session
            onSetupRequested: step => page.openSetup(step)
            onSystemInfoRequested: {
                page.revealRequested()
                page.session.showSystemInfo()
            }
        }
    }
    Connections {
        target: SharedUiPreferences
        function onUiChanged() {
            if (page.settingsVisible && SharedUiPreferences.ui)
                page.session.ui = SharedUiPreferences.ui
        }
    }
    Shortcut {
        sequence: "Ctrl+,"
        enabled: page.shown && !page.settingsVisible
        onActivated: page.settingsRequested()
    }
}
