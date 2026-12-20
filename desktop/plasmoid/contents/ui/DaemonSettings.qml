/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import "SettingsEdits.js" as Edits
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * The settings the daemon stores (src/happy_bot/settings.py), loaded
 * for one page of the applet's settings dialog, with the page's status line.
 *
 * Every daemon-backed settings page (ConfigSetup.qml, ConfigBehavior.qml,
 * ConfigHistory.qml, ConfigRoutines.qml, ConfigAdvanced.qml) puts one of
 * these at the top of its column and hands it to its sections as their
 * `page`; the setup wizard (FirstRunSetup.qml) keeps one too. Sections read
 * `settings`, change them through `save`, show outcomes through `report`, and
 * make other requests through `client`.
 *
 * `settings` is the daemon's redacted copy (`GET /settings`): secrets arrive
 * as null and are sent back as null, which the daemon treats as "keep what is
 * stored". Three read-only values come with it: `effectiveFolders` (where
 * each standard folder is now), `terminals` (installed terminals the
 * assistant can open) and `suggestedInstructions` (the default text of the
 * user's instructions).
 *
 * `save(mutate, then)` captures a form edit immediately and sends queued edits
 * in order. A stale revision triggers one fresh read. Only disjoint changes
 * can be retried. A refusal shows a message and refreshes the controls.
 *
 * The status strip appears while loading and when there is feedback to show.
 * Settings → Setup (SetupOverview.qml) holds the app-wide self-check.
 */
ColumnLayout {
    id: store

    property var settings: null
    property var effectiveFolders: ({})
    property var rankedModels: []
    property var terminals: []
    property string suggestedInstructions: ""
    property string message: ""
    property bool messageIsError: false
    property bool offline: false
    readonly property bool ready: settings !== null
    property var client: daemon
    property int readGeneration: 0
    property var pending: []
    property var draft: null
    property bool versionedSettings: false
    readonly property bool saving: pending.length > 0
    onSettingsChanged: {
        ++readGeneration;
        if (settings && settings._revision) versionedSettings = true;
    }

    visible: !ready || offline || message.length > 0
    spacing: Kirigami.Units.smallSpacing

    DaemonClient {
        id: daemon
        configuredUrl: SharedUiPreferences.configuredUrl
    }

    Component.onCompleted: reload()

    function report(text, isError) {
        store.message = text || "";
        store.messageIsError = isError === true;
    }

    function accept(data) {
        if (store.offline) store.report("", false);
        store.offline = false;
        store.rankedModels = data.ranked_models || [];
        store.settings = data.settings;
        store.effectiveFolders = data.effective_folders || {};
        store.terminals = data.terminals || [];
        store.suggestedInstructions = data.suggested_instructions || "";
    }

    function reload() {
        if (store.saving) return; // The last write refreshes the view.
        const generation = ++store.readGeneration;
        store.client.request("GET", "/settings", null, function(data) {
            if (store && generation === store.readGeneration) store.accept(data);
        }, function(data) {
            if (!store || generation !== store.readGeneration) return;
            store.offline = true;
            store.report(data.error || Messages.i18n("The assistant is not running"), true);
        });
    }

    function save(mutate, then, failed) {
        if (!store.settings) return;
        ++store.readGeneration;
        const base = store.draft || store.settings;
        const changed = Edits.copy(base);
        mutate(changed);
        store.draft = changed;
        store.pending = store.pending.concat([{ changes: Edits.edits(base, changed), then, failed }]);
        if (store.pending.length === 1) store.sendNext(false);
    }

    function refreshBeforeRetry() {
        store.client.request("GET", "/settings", null, function(data) {
            if (!store) return;
            store.accept(data);
            store.sendNext(true);
        }, function(data) {
            if (store) store.finish(data, false);
        });
    }

    function sendNext(retried) {
        // A service-specific response may have replaced our page snapshot.
        // Older daemons never supply a revision, even on a fresh GET.
        if (!retried && store.versionedSettings && !store.settings._revision) {
            store.refreshBeforeRetry();
            return;
        }
        const changed = Edits.apply(store.settings, store.pending[0].changes);
        if (!changed) {
            store.finish({ error: Messages.i18n("This setting changed in another window. Check the new value and try again.") }, false);
            return;
        }
        store.client.request("PUT", "/settings", { settings: changed }, function(data) {
            if (store) store.finish(data, true);
        }, function(data) {
            if (!store) return;
            if (!retried && data.code === "stale") store.refreshBeforeRetry();
            else store.finish(data, false);
        });
    }

    function finish(data, ok) {
        const item = store.pending[0];
        const message = data.error || Messages.i18n("That could not be saved");
        store.settings = ok ? data.settings : Edits.copy(store.settings);
        store.report(ok ? (data.warning || Messages.i18n("Saved.")) : message, !ok || !!data.warning);
        store.pending = store.pending.slice(1);
        if (store.saving) {
            store.sendNext(false);
        } else {
            store.draft = null;
            store.reload();
        }
        if (ok && item.then) item.then();
        if (!ok && item.failed) item.failed(message);
    }

    ClosableMessage {
        objectName: "settingsMessage"
        Layout.fillWidth: true
        message: store.message
        type: store.messageIsError ? Kirigami.MessageType.Error : Kirigami.MessageType.Positive
        onDismissed: store.message = ""
    }

    ThemedControls.Button {
        visible: store.offline
        text: Messages.i18n("Try again")
        icon.name: "view-refresh"
        onClicked: store.reload()
    }

    RowLayout {
        visible: !store.ready && !store.offline
        ThemedControls.BusyIndicator {
            running: parent.visible
            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
        }
        QQC2.Label { text: Messages.i18n("Loading settings…") }
    }
}
