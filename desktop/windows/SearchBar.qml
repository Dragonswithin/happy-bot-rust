// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Window
import org.kde.kirigami as Kirigami
import "messages.js" as Messages
import "barInput.js" as BarInput
import "HappyBot/Bridge" as Bridge

/**
 * The search bar on Windows: the field Plasma shows in its panel (PanelBar)
 * with its results above it (FileResults), in one window centred above the
 * taskbar. The global shortcut opens and closes it.
 *
 * It follows ui/main.qml, which does the same for the panel: recent items
 * before anything is typed, Enter opens the selected result, and only the Ask
 * row or a deliberate choice sends text to a model. It searches in the
 * session of `app`, the floating Happy Bot, and hands over to its window for
 * a conversation, an article, a web page or an error. A click elsewhere,
 * Escape and an opened result close it.
 */
Window {
    id: bar

    required property FloatingApp app
    readonly property var session: app.session
    readonly property bool mascot: session.ui.robot_mascot !== false
    readonly property string query: field.text.trim()
    readonly property bool listing: query.length > 0 ? session.searching || session.searchedText.length > 0
                                                     : session.showingRecent && session.hits.length > 0
    property rect area  // the screen without its taskbar
    property string shortcut: standardShortcut
    readonly property string standardShortcut: "Ctrl+Alt+Space"

    transientParent: null
    title: Messages.i18n("Search with Happy Bot")
    flags: Qt.Tool | Qt.FramelessWindowHint | Qt.WindowStaysOnTopHint
    color: "transparent"
    width: Math.min(area.width, Kirigami.Units.gridUnit * Math.max(24, session.ui.popup_width ?? 30))
    height: surface.height
    x: Math.round(area.x + (area.width - width) / 2)
    y: Math.round(area.y + area.height - height - Kirigami.Units.largeSpacing)
    onActiveChanged: {
        if (active) asking.stop();
        if (!active && visible) leaving.restart(); else leaving.stop();
    }

    function adopt(ui) { shortcut = ui.search_shortcut ?? standardShortcut; }
    function open() {
        if (app.expanded) app.close();
        if (session.pendingApprovals > 0) {
            app.openForApplication();
            return;
        }
        area = app.controls.workArea();
        session.captureApplication();
        visible = true;
        requestActivate();
        asking.left = 10;
        asking.restart();
        field.takeFocus();
        if (!query) session.showRecent();
    }
    function dismiss() {
        leaving.stop();
        asking.stop();
        visible = false;
        selection.reset();
        field.setText("");
        if (!app.expanded) session.clearSearch();
    }
    function ask(text) {
        if (!text) return;
        dismiss();
        app.open();
        app.page.parkChat();
        if (session.busy) app.page.setInput(text);
        else app.page.ask(text);
    }
    function openHit(hit) {
        if (hit.action?.type === "conversation" || hit.source === "library") {
            dismiss();
            app.open();
        }
        app.page.activate(hit);
        if (hit.action?.type === "character" || hit.action?.type === "copy") dismiss();
    }
    function accept(text) {
        if (!text && selection.index < 0) {
            dismiss();
            app.open();
            if (session.needsSetup) app.page.openSetup("");
        } else if (!selection.explicitAsk && BarInput.isWebAddress(text)) {
            dismiss();
            app.open();
            app.page.parkChat();
            app.page.openWeb(text);
        } else if (!app.page.opening) {
            selection.accept(text);
        }
    }

    // Opening a result or a menu may take the focus for a moment.
    Timer {
        id: leaving
        interval: 300
        onTriggered: if (!bar.active && !bar.app.page.opening && !bar.session.listening) bar.dismiss()
    }
    // Windows may refuse the keyboard for a moment, while a panel of the taskbar closes.
    Timer {
        id: asking
        property int left: 0
        interval: 50
        repeat: true
        onTriggered: {
            if (bar.active || left-- <= 0) stop();
            else bar.requestActivate();
        }
    }
    Bridge.UpdateGuard { id: guard; needed: bar.visible }
    Bridge.GlobalShortcut {
        objectName: "searchShortcut"
        sequence: bar.session.uiLoaded ? bar.shortcut : ""
        onActivated: bar.visible ? bar.dismiss() : bar.open()
        onChanged: if (problem) bar.app.controls.tell(problem + " " + Messages.i18n("Settings > Keyboard Shortcuts changes it."))
    }
    // The latest news counts. Settings writes through SharedUiPreferences, so a change there
    // works at once. The session hears a little later, also of changes made elsewhere.
    Connections {
        target: SharedUiPreferences
        function onUiChanged() { if (SharedUiPreferences.ui) bar.adopt(SharedUiPreferences.ui); }
    }
    Connections {
        target: bar.session
        function onUiChanged() { bar.adopt(bar.session.ui); }
    }
    SearchSelection {
        id: selection
        session: bar.session
        query: bar.query
        active: bar.visible
        recentOnEmpty: true
        onActivate: hit => bar.openHit(hit)
        onAsk: text => bar.ask(text)
        onRecall: delta => {
            const page = bar.app.page;
            if (!page.sent.length) return;
            page.recall = Math.max(0, Math.min(page.sent.length, page.recall + delta));
            field.setText(page.sent[page.recall] || "");
            selection.edited(field.text);
        }
    }
    Connections {
        target: bar.app.page
        function onActivatedResult() { if (bar.visible) bar.dismiss(); }
        function onActivationFailed(message) {
            if (!bar.visible) return;
            bar.dismiss();
            bar.app.open();
            bar.session.appendEntry("error", message);
        }
    }

    AssistantSurface {
        id: surface
        width: parent.width
        height: (results.visible ? results.height + Kirigami.Units.smallSpacing : 0) + field.height
            + Kirigami.Units.smallSpacing * 2
        nativeLook: !bar.mascot
        accent: Look.assistantAccent(bar.mascot, bar.session.ui.robot_style ?? "pip", Kirigami.Theme.highlightColor)

        FileResults {
            id: results
            objectName: "searchBarResults"
            visible: bar.listing
            anchors { left: parent.left; right: parent.right; top: parent.top; topMargin: Kirigami.Units.smallSpacing }
            height: Math.round(Math.min(naturalHeight, bar.area.height - field.height - Kirigami.Units.gridUnit * 2,
                                        Kirigami.Units.gridUnit * (bar.session.ui.popup_height ?? 26)))
            session: bar.session
            query: bar.query
            selectedIndex: selection.index
            explicitAsk: selection.explicitAsk
            assistantIcon: Look.assistantIcon(bar.mascot, bar.session.ui.robot_style ?? "pip")
            useRobotMascot: bar.mascot
            nativeLook: surface.nativeLook
            accent: surface.accent
            onResultActivated: hit => bar.openHit(hit)
            onFileActionRequested: (hit, action) => {
                if (action === "ask") {
                    bar.dismiss();
                    bar.app.open();
                }
                bar.app.page.fileActionRequested(hit, action);
            }
            onAskRequested: text => bar.ask(text)
        }
        PanelBar {
            id: field
            objectName: "searchBarField"
            anchors {
                left: parent.left; right: parent.right; bottom: parent.bottom
                margins: Kirigami.Units.smallSpacing
            }
            height: Look.touchTarget
            enabled: !guard.blocked
            nativeLook: surface.nativeLook
            accent: surface.accent
            robotStyle: bar.session.ui.robot_style ?? "pip"
            activity: bar.app.activity
            animateMascot: bar.mascot && bar.session.ui.mascot_animations !== false
            iconName: Look.assistantIcon(bar.mascot, robotStyle)
            iconDescription: bar.app.activity.description()
            busy: bar.session.busy
            statusText: bar.session.needsSetup && bar.session.status !== "offline"
                ? Messages.i18n("Type here, or press Enter to set up") : bar.session.statusText
            offline: bar.session.status === "offline" || bar.session.needsSetup
            voiceEnabled: bar.session.voiceEnabled
            listening: bar.session.listening
            voiceProblem: bar.session.voiceProblem
            onFocusRequested: takeFocus()
            onAccepted: text => bar.accept(text)
            onTextEdited: text => {
                if (bar.session.finding || bar.session.reader.article) bar.session.stopFinding();
                selection.edited(text);
            }
            onSelectionMove: delta => selection.move(delta)
            onActionsRequested: results.openSelectedMenu()
            onCompleteRequested: {
                const hit = bar.session.hits[Math.max(0, selection.index)];
                if (!hit) return;
                setText(hit.title);
                selection.edited(hit.title);
            }
            onDismissed: bar.dismiss()
            onIconClicked: { bar.dismiss(); bar.app.open(); }
            onMenuRequested: bar.app.menuRequested()
            onMicClicked: bar.session.talk(text => bar.ask(text), () => takeFocus())
        }
    }
}
