/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * Which browser results Happy Bot shows, on the setup wizard's Web search
 * step (FirstRunSetup.qml): bookmarks and recently visited websites (the
 * `ui` settings `search_bookmarks` and `search_history`, saved through
 * `POST /ui`), which also supply Search the web's Frequent sites, and the
 * sites the user hid from Frequent sites, each of which can be restored
 * (`POST /web/site`, `unhide`). `page` is the wizard's DaemonSettings.qml
 * store; a failed change is reported there and the settings read again.
 */
ColumnLayout {
    id: results
    required property var page
    property bool nativeLook: false
    property color accent: Kirigami.Theme.highlightColor
    spacing: Kirigami.Units.smallSpacing

    function change(key, enabled) {
        page.client.request("POST", "/ui", { changes: { [key]: enabled } }, function(data) {
            results.page.settings = Object.assign({}, results.page.settings, { ui: data.ui });
            results.page.report(Messages.i18n("Saved."), false);
        }, function(data) {
            results.page.report(data.error || Messages.i18n("That search setting could not be saved."), true);
            results.page.reload();
        });
    }

    Kirigami.Heading {
        level: 4
        text: Messages.i18n("Browser results")
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Choose which of your browser's results appear in Happy Bot. Recently visited websites also supply the Frequent sites in Search the web.")
    }
    SetupCheckBox {
        objectName: "browserBookmarks"
        accent: results.accent
        nativeLook: results.nativeLook
        text: Messages.i18n("Bookmarks")
        checked: results.page.settings?.ui?.search_bookmarks === true
        onToggled: results.change("search_bookmarks", checked)
    }
    SetupCheckBox {
        objectName: "browserHistory"
        accent: results.accent
        nativeLook: results.nativeLook
        text: Messages.i18n("Recently visited websites")
        checked: results.page.settings?.ui?.search_history === true
        onToggled: results.change("search_history", checked)
    }
    ColumnLayout {
        Layout.fillWidth: true
        visible: hiddenSites.count > 0
        QQC2.Label { text: Messages.i18n("Sites hidden from Frequent sites") }
        RowLayout {
            Layout.fillWidth: true
            AssistantComboBox {
                id: hiddenSites
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                nativeLook: results.nativeLook
                accent: results.accent
                model: results.page.settings?.ui?.web_hidden ?? []
                Accessible.name: Messages.i18n("Hidden site to restore")
            }
            ThemedControls.Button {
                text: Messages.i18n("Restore site")
                icon.name: "edit-undo"
                enabled: hiddenSites.currentIndex >= 0
                onClicked: results.page.client.request("POST", "/web/site",
                    { url: hiddenSites.currentText, action: "unhide" }, () => results.page.reload(),
                    data => results.page.report(data.error || Messages.i18n("Could not restore this site."), true))
            }
        }
    }
}
