/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami
import org.kde.plasma.components as PlasmaComponents3
import "localPaths.js" as LocalPaths

/**
 * The search results, in the popup's finders (ResultsView.qml,
 * `AssistantSession.finder`: "Find a file", and "Search the web", whose
 * pages show under "On the web" with their address and snippet, after the
 * offline library's pages under "Offline library" once it is set up)
 * and above the panel's search bar
 * (PanelResults.qml): one row per result in `session.hits`, each kind under
 * a heading where it starts (Answer, Applications, Settings, Bookmarks, Recent websites,
 * Saved chats, Files: `Look.hitGroup`), applications first; quick results
 * show their icon and kind, files their file-type icon, name and folder; "Searching…", a "nothing matches" line or
 * the finder's hint while there are none; a problem line when the finder's
 * search failed (`session.searchError`); and below them an "Ask Happy Bot
 * about …" row (in the finders, "Ask Happy Bot to find …", "… to search the web for …" or, on
 * the Calculate page, "… to work out …") for the typed
 * `query`. The results scroll; the ask row is pinned under them so it
 * always shows whole, however many results there are. It is highlighted
 * while no result is selected (`selectedIndex` -1), so it is plain when
 * Enter asks rather than opens.
 *
 * Photos (`kind` "photo", under "Photos") show their thumbnail and when, where
 * and who. One from the user's Immich (`immich_url`) opens in Immich, and the
 * menu adds "Open file" (and Show in folder, Copy path) when Immich keeps the
 * file on this computer; one from Happy Bot's own photo search is a file here
 * and opens like one. Documents found by their contents show the
 * passage that matched.
 *
 * Characters (emoji, symbols) show their glyph in place of an icon. While
 * the empty bar's suggestions are shown (`session.showingRecent`), the same
 * hits are drawn as chips, a row of small buttons under each "Recent …"
 * heading (`RecentChips`), in the same order, so `selectedIndex` means the
 * same thing in both forms.
 *
 * `selectedIndex` (owned by main.qml) is only drawn, and the scroll follows
 * it; new matches start at the top. A match can be clicked
 * (`resultActivated(hit)`), dragged into another application with a mouse
 * (a finger's swipe scrolls the list instead), or given a
 * menu action with a right-click, a press held on the row, its "More actions"
 * button (`resultMenu`, so a finger needs neither) or `openSelectedMenu` (the
 * Menu key): a
 * file's `fileActionRequested(hit, action)` with "reveal", "copy", "phone"
 * (send it to the phone) or "ask"; an application's Update, Uninstall and
 * Start at login, which this component asks the daemon about and carries
 * out itself (`session.appInfo`, `session.appAction`: the first two open a
 * terminal where the user confirms). The ask row emits `askRequested(query)`. `naturalHeight` is the exact height
 * of everything unscrolled, from plain columns, so the window can size to
 * it without jumping. The component keeps no other state.
 */
Item {
    id: results
    property var popup: null
    property bool nativeLook: popup?.nativeLook ?? false
    property color accent: popup?.accent ?? Kirigami.Theme.highlightColor

    required property var session
    property string query: ""
    property int selectedIndex: -1
    property bool explicitAsk: popup?.explicitAsk ?? false
    property string assistantIcon: ""
    property bool useRobotMascot: false

    readonly property bool hasHits: session.hits.length > 0
    readonly property bool chips: session.showingRecent
    readonly property bool web: session.finder === "web"
    readonly property bool calculate: session.finder === "calculate"
    readonly property bool hasSearchError: session.searchError.length > 0
    readonly property real naturalHeight: filesColumn.implicitHeight + (askRow.visible ? askRow.implicitHeight : 0)

    signal resultActivated(var hit)
    signal fileActionRequested(var hit, string action)
    signal askRequested(string text)
    readonly property bool canSendToPhone: !(session.missing || []).includes("phone")
    signal selectedMenuRequested()

    /** Opens the selected match's actions menu, as a right-click does. */
    function openSelectedMenu() {
        results.selectedMenuRequested();
    }

    WebSiteMenu {
        nativeLook: results.nativeLook
        accent: results.accent
        id: webMenu
        objectName: "webResultMenu"
        property var hit: null
        readonly property string location: hit?.location || hit?.action?.target || ""
        readonly property var link: ({ kind: "link", title: hit?.title || "", location })
        site: hit ? { location, pinned: (results.session.webStartData?.sites || []).some(
            item => item.pinned && item.host === hit.site_host) } : null
        onSiteActionRequested: (site, action) => results.session.changeWebSite(site.location, action)

        ThemedControls.MenuItem {
            text: Messages.i18n("Remove from recent")
            icon.name: "edit-clear-history"
            visible: webMenu.hit?.action?.type === "visited"
            height: visible ? implicitHeight : 0
            onTriggered: results.session.removeRecent(webMenu.hit)
        }
        QQC2.MenuSeparator {}
        ThemedControls.MenuItem {
            text: Messages.i18n("Open")
            icon.name: "internet-web-browser"
            onTriggered: results.resultActivated(webMenu.hit)
        }
        ThemedControls.MenuItem {
            text: Messages.i18n("Copy link")
            icon.name: "edit-copy"
            onTriggered: results.fileActionRequested(webMenu.link, "copy")
        }
        ThemedControls.MenuItem {
            text: Messages.i18n("Send to phone")
            icon.name: "kdeconnect"
            visible: results.canSendToPhone
            height: visible ? implicitHeight : 0
            onTriggered: results.fileActionRequested(webMenu.link, "phone")
        }
        ThemedControls.MenuItem {
            text: Messages.i18n("Ask about this")
            icon.name: "help-contents"
            onTriggered: results.fileActionRequested(webMenu.link, "ask")
        }
    }

    PopupScrollView {
        popup: results.popup
        id: filesView

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.bottom: askRow.visible ? askRow.top : parent.bottom
        QQC2.ScrollBar.horizontal.policy: QQC2.ScrollBar.AlwaysOff

        Flickable {

            // Flickable.acceptedButtons needs Qt 6.9. Older Qt (Debian 13) lacks it.
            Component.onCompleted: if ("acceptedButtons" in this) acceptedButtons = Qt.NoButton
            id: filesFlick

            contentWidth: width
            contentHeight: filesColumn.implicitHeight
            flickableDirection: Flickable.VerticalFlick
            boundsBehavior: Flickable.StopAtBounds
            clip: true

            // New matches start at the top; Down and Up keep the selected one in sight.
            Connections {
                target: results.session
                function onHitsChanged() {
                    filesFlick.contentY = 0;
                }
            }
            Connections {
                target: results
                function onSelectedIndexChanged() {
                    const row = hitRows.itemAt(results.selectedIndex);
                    if (!row) {
                        return;
                    }
                    if (row.y < filesFlick.contentY) {
                        filesFlick.contentY = row.y;
                    } else if (row.y + row.height > filesFlick.contentY + filesFlick.height) {
                        filesFlick.contentY = row.y + row.height - filesFlick.height;
                    }
                }
            }

            ColumnLayout {
                id: filesColumn

                width: filesFlick.width
                spacing: 0

                RecentChips {
                    nativeLook: results.nativeLook
                    Layout.fillWidth: true
                    visible: results.chips
                    hits: results.chips ? results.session.hits : []
                    selectedIndex: results.selectedIndex
                    accent: results.accent
                    onActivated: hit => results.resultActivated(hit)
                    onRemoveRequested: hit => results.session.removeRecent(hit)
                }

                Repeater {
                    id: hitRows
                    model: results.chips ? [] : results.session.hits

                        // One result, under a heading where a new kind of result starts (Applications, Files...).
                        ColumnLayout {
                            id: entry

                            required property int index
                            required property var modelData
                            readonly property string group: Look.hitGroup(modelData)
                            readonly property string siteHost: results.web ? modelData.site_host || "" : ""
                            readonly property bool isFile: modelData.kind !== "quick"
                            readonly property bool isPhoto: modelData.kind === "photo"
                            readonly property bool inImmich: isPhoto && !!modelData.immich_url
                            readonly property bool isApp: modelData.kind === "quick" && modelData.action.type === "launch"
                            readonly property bool startsGroup: index === 0
                                || Look.hitGroup(results.session.hits[index - 1]) !== group

                            Layout.fillWidth: true
                            spacing: 0

                            Kirigami.Heading {
                                Layout.fillWidth: true
                                Layout.leftMargin: Kirigami.Units.largeSpacing
                                Layout.topMargin: entry.index === 0 ? Kirigami.Units.smallSpacing : Kirigami.Units.largeSpacing
                                Layout.bottomMargin: Kirigami.Units.smallSpacing
                                visible: entry.startsGroup
                                level: 5
                                text: Look.hitGroupTitle(entry.group)
                                opacity: 0.7
                                Accessible.role: Accessible.Heading
                            }

                            PlasmaComponents3.ItemDelegate {
                                id: row
                                objectName: "resultRow-" + entry.index
                                function openMenu(x, y) {
                                    if (entry.siteHost) {
                                        webMenu.hit = entry.modelData;
                                        webMenu.popup(row, x, y);
                                    } else if (entry.isFile) {
                                        fileMenu.popup(row, x, y);
                                    } else if (entry.isApp) {
                                        appMenu.show(row, x, y);
                                    }
                                }

                                Connections {
                                    target: results
                                    function onSelectedMenuRequested() {
                                        if (entry.index !== results.selectedIndex) {
                                            return;
                                        }
                                        row.openMenu(0, row.height);
                                    }
                                }

                                Layout.fillWidth: true
                                highlighted: entry.index === results.selectedIndex
                                background: AccentSelection { control: row; accent: results.accent }
                                Accessible.name: Look.hitWhere(entry.modelData).length > 0
                                    ? Messages.i18n("%1, in %2", entry.modelData.title, Look.hitWhere(entry.modelData)) : entry.modelData.title
                                onClicked: results.resultActivated(entry.modelData)
                                Keys.onPressed: event => {
                                    if (entry.siteHost && (event.key === Qt.Key_Menu
                                            || (event.key === Qt.Key_F10 && event.modifiers & Qt.ShiftModifier))) {
                                        row.openMenu(0, row.height);
                                        event.accepted = true;
                                    }
                                }

                                // A file match can be dragged into another application.
                                Drag.dragType: Drag.Automatic
                                Drag.supportedActions: Qt.CopyAction
                                Drag.mimeData: entry.modelData.kind === "quick" ? ({})
                                    : ({ "text/uri-list": entry.modelData.location.indexOf("://") > 0 ? entry.modelData.location
                                                          : LocalPaths.url(entry.modelData.location),
                                         "text/plain": entry.modelData.location })
                                Drag.active: rowDrag.active
                                // By mouse or touchpad only: a finger's swipe over the rows scrolls them (roadmap Phase 27).
                                DragHandler {
                                    id: rowDrag
                                    enabled: entry.modelData.kind !== "quick"
                                    acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                                    target: null
                                }

                                // A file's or an application's own actions, on right-click, press and hold, or "More actions".
                                onPressAndHold: if (entry.siteHost !== "" || entry.isFile || entry.isApp) row.openMenu(pressX, pressY)
                                TapHandler {
                                    acceptedButtons: Qt.RightButton
                                    enabled: entry.siteHost !== "" || entry.isFile || entry.isApp
                                    onTapped: point => row.openMenu(point.position.x, point.position.y)
                                }

                                AssistantMenu {
                                    nativeLook: results.nativeLook
                                    accent: results.accent
                                    id: appMenu

                                    property var info: null  // from session.appInfo; null until it answers
                                    readonly property string path: entry.isApp ? entry.modelData.action.target : ""

                                    /** Opens the menu (at the pointer, or at `x`,`y` in `item`) and asks what it can offer. */
                                    function show(item, x, y) {
                                        appMenu.info = null;
                                        results.session.appInfo(appMenu.path, info => appMenu.info = info);
                                        if (item) {
                                            appMenu.popup(item, x, y);
                                        } else {
                                            appMenu.popup();
                                        }
                                    }

                                    ThemedControls.MenuItem {
                                        text: Messages.i18n("Open")
                                        icon.name: "system-run"
                                        onTriggered: results.resultActivated(entry.modelData)
                                    }
                                    ThemedControls.MenuItem {
                                        text: Messages.i18n("Update…")
                                        icon.name: "update-none"
                                        enabled: !!(appMenu.info && appMenu.info.update)
                                        onTriggered: results.session.appAction(appMenu.path, "update")
                                    }
                                    ThemedControls.MenuItem {
                                        text: Messages.i18n("Uninstall…")
                                        icon.name: "edit-delete-remove"
                                        enabled: !!(appMenu.info && appMenu.info.uninstall)
                                        onTriggered: results.session.appAction(appMenu.path, "uninstall")
                                    }
                                    ThemedControls.MenuItem {
                                        text: Messages.i18n("Start at login")
                                        checkable: true
                                        checked: !!(appMenu.info && appMenu.info.autostart)
                                        enabled: appMenu.info !== null
                                        onTriggered: results.session.appAction(appMenu.path, checked ? "autostart_on" : "autostart_off")
                                    }
                                }

                                AssistantMenu {
                                    nativeLook: results.nativeLook
                                    accent: results.accent
                                    id: fileMenu
                                    objectName: "fileActionMenu"

                                    ThemedControls.MenuItem {
                                        text: entry.inImmich ? Messages.i18n("Open in Immich") : Messages.i18n("Open")
                                        icon.name: entry.inImmich ? "internet-web-browser" : "document-open"
                                        onTriggered: results.resultActivated(entry.modelData)
                                    }
                                    // An Immich photo's own file, when Immich keeps it on this computer.
                                    ThemedControls.MenuItem {
                                        objectName: "openPhotoFile"
                                        visible: entry.inImmich
                                        text: Messages.i18n("Open file")
                                        icon.name: "document-open"
                                        enabled: !!entry.modelData.location
                                        onTriggered: results.resultActivated(Object.assign({}, entry.modelData, {kind: "file"}))
                                    }
                                    ThemedControls.MenuItem {
                                        text: Messages.i18n("Show in folder")
                                        icon.name: "document-open-folder"
                                        enabled: entry.modelData.kind !== "link" && !!entry.modelData.location
                                        onTriggered: results.fileActionRequested(entry.modelData, "reveal")
                                    }
                                    ThemedControls.MenuItem {
                                        text: entry.modelData.kind === "link" ? Messages.i18n("Copy link") : Messages.i18n("Copy path")
                                        icon.name: "edit-copy"
                                        enabled: !entry.isPhoto || !!entry.modelData.location
                                        onTriggered: results.fileActionRequested(entry.modelData, "copy")
                                    }
                                    ThemedControls.MenuItem {
                                        text: Messages.i18n("Send to phone")
                                        icon.name: "kdeconnect"
                                        visible: results.canSendToPhone
                                        height: visible ? implicitHeight : 0
                                        enabled: entry.modelData.kind === "file" || entry.modelData.kind === "link"
                                        onTriggered: results.fileActionRequested(entry.modelData, "phone")
                                    }
                                    ThemedControls.MenuItem {
                                        text: Messages.i18n("Ask about this")
                                        icon.name: results.useRobotMascot ? "" : results.assistantIcon
                                        icon.source: results.assistantIcon.startsWith("file:") ? results.assistantIcon : ""
                                        icon.color: "transparent"
                                        enabled: !entry.isPhoto || !!entry.modelData.location
                                        onTriggered: results.fileActionRequested(entry.modelData, "ask")
                                    }
                                }

                                contentItem: RowLayout {
                                    spacing: Kirigami.Units.largeSpacing

                                    // A photo shows its thumbnail: fetched by the daemon from Immich, or for Happy
                                    // Bot's own photo search the cached thumbnail or the photo itself, scaled down.
                                    Image {
                                        id: photoThumbnail
                                        objectName: "photoThumbnail"
                                        visible: entry.isPhoto && status === Image.Ready
                                        source: entry.isPhoto ? entry.modelData.thumbnail || "" : ""
                                        sourceSize.width: Kirigami.Units.iconSizes.large * 2
                                        sourceSize.height: Kirigami.Units.iconSizes.large * 2
                                        fillMode: Image.PreserveAspectCrop
                                        asynchronous: true
                                        Layout.preferredWidth: Kirigami.Units.iconSizes.large
                                        Layout.preferredHeight: Kirigami.Units.iconSizes.large
                                    }
                                    Kirigami.Icon {
                                        visible: !entry.modelData.glyph && !photoThumbnail.visible
                                        source: Look.hitIcon(entry.modelData)
                                        Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                                        Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                                    }

                                    // An emoji or symbol shows itself.
                                    PlasmaComponents3.Label {
                                        visible: !!entry.modelData.glyph
                                        text: entry.modelData.glyph || ""
                                        textFormat: Text.PlainText
                                        horizontalAlignment: Text.AlignHCenter
                                        font.pixelSize: Math.round(Kirigami.Units.iconSizes.medium * 0.8)
                                        Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                                        Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                                        Accessible.ignored: true
                                    }

                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 0

                                        PlasmaComponents3.Label {
                                            Layout.fillWidth: true
                                            text: entry.modelData.title
                                            font.weight: entry.siteHost ? Font.DemiBold : Font.Normal
                                            elide: Text.ElideRight
                                            textFormat: Text.PlainText
                                        }

                                        PlasmaComponents3.Label {
                                            Layout.fillWidth: true
                                            text: entry.siteHost || Look.hitWhere(entry.modelData)
                                            elide: entry.group === "web" || entry.group === "library" ? Text.ElideRight : Text.ElideMiddle
                                            textFormat: Text.PlainText
                                            font: Kirigami.Theme.smallFont
                                            opacity: 0.65
                                        }
                                        PlasmaComponents3.Label {
                                            Layout.fillWidth: true
                                            // A web page's summary, or the passage a document matched by its contents.
                                            visible: (entry.siteHost !== "" || entry.modelData.source === "semantic") && text !== ""
                                            text: entry.modelData.snippet || ""
                                            textFormat: Text.PlainText
                                            wrapMode: Text.Wrap
                                            maximumLineCount: 2
                                            elide: Text.ElideRight
                                            opacity: 0.85
                                        }
                                    }

                                    // The row's own actions, shown, so a finger needs no right-click (roadmap Phase 27).
                                    ThemedControls.ToolButton {
                                        objectName: "resultMenu"
                                        visible: entry.siteHost !== "" || entry.isFile || entry.isApp
                                        icon.name: "overflow-menu"
                                        text: Messages.i18n("More actions")
                                        display: QQC2.AbstractButton.IconOnly
                                        focusPolicy: Qt.NoFocus  // the keyboard has the Menu key
                                        onClicked: row.openMenu(0, row.height)
                                        AssistantToolTip {
                                            nativeLook: results.nativeLook
                                            accent: results.accent
                                            text: parent.text
                                            visible: parent.hovered
                                        }
                                    }
                                }
                            }
                        }
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        Layout.margins: Kirigami.Units.largeSpacing
                        visible: !results.hasHits && !results.hasSearchError
                            && (results.session.finding || results.session.searchedText.length > 0)
                        wrapMode: Text.Wrap
                        opacity: 0.7
                        text: results.session.searching ? Messages.i18n("Searching…")
                            : results.web && results.session.searchedText.length > 0 ? Messages.i18n("Nothing found on the web. Ask Happy Bot below.")
                            : results.calculate && results.session.searchedText.length > 0 ? Messages.i18n("No answer for that here. Ask Happy Bot below.")
                            : results.session.searchedText.length > 0 ? Messages.i18n("Nothing on this computer matches. Ask Happy Bot below.")
                            : results.web ? Messages.i18n("Type what to look up; pages from the web show here. Enter opens the top one.")
                            : results.calculate ? Messages.i18n("Type a sum (12*7+3), a conversion (5 km in miles, 100 usd in eur), a date (3 weeks from friday), a time somewhere (time in tokyo) or a character (euro sign). Enter copies the answer.")
                            : Messages.i18n("Type the name of an application, a setting or a file; what matches shows here. Enter opens the top one.")
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Layout.margins: Kirigami.Units.smallSpacing
                        visible: results.hasSearchError
                        spacing: Kirigami.Units.largeSpacing

                        Kirigami.Icon {
                            source: "dialog-warning"
                            Layout.preferredWidth: Kirigami.Units.iconSizes.smallMedium
                            Layout.preferredHeight: Kirigami.Units.iconSizes.smallMedium
                        }

                        PlasmaComponents3.Label {
                            Layout.fillWidth: true
                            text: results.session.searchErrorCode === "not_configured"
                                ? (results.web ? Messages.i18n("Web search is not set up yet.") : Messages.i18n("File search is not set up yet."))
                                : results.web ? Messages.i18n("Web search is not responding. Try again in a moment.")
                                : Messages.i18n("File search is not responding. Try again in a moment.")
                            wrapMode: Text.Wrap
                        }
                    }
                    // The service's own words, shown rather than in a hover tooltip (roadmap Phase 27).
                    PlasmaComponents3.Label {
                        objectName: "searchErrorDetail"
                        Layout.fillWidth: true
                        Layout.leftMargin: Kirigami.Units.largeSpacing * 2 + Kirigami.Units.iconSizes.smallMedium
                        Layout.rightMargin: Kirigami.Units.smallSpacing
                        visible: results.hasSearchError && results.session.searchErrorCode !== "not_configured"
                            && !!results.session.searchError
                        text: results.session.searchError || ""
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        font: Kirigami.Theme.smallFont
                        opacity: 0.7
                    }
            }
        }
    }

    PlasmaComponents3.ItemDelegate {
        id: askRow
        objectName: "askRow"
        implicitHeight: Math.max(Look.touchTarget, implicitContentHeight + topPadding + bottomPadding)
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        visible: results.query.length > 0
        highlighted: results.explicitAsk
        background: AccentSelection { control: askRow; accent: results.accent }
        Accessible.name: Messages.i18n("Ask the assistant: %1", results.query)
        onClicked: results.askRequested(results.query)

        contentItem: RowLayout {
            spacing: Kirigami.Units.largeSpacing

            Kirigami.Icon {
                source: results.assistantIcon
                Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                Layout.preferredHeight: Kirigami.Units.iconSizes.medium
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: 0

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: results.web ? Messages.i18n("Ask Happy Bot to search the web for “%1”", results.query)
                        : results.calculate ? Messages.i18n("Ask Happy Bot to work out “%1”", results.query)
                        : results.session.finding ? Messages.i18n("Ask Happy Bot to find “%1”", results.query)
                        : Messages.i18n("Ask Happy Bot about “%1”", results.query)
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                }

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: askRow.highlighted ? Messages.i18n("Press Enter") : Messages.i18n("Tap or click to ask")
                    font: Kirigami.Theme.smallFont
                    opacity: 0.65
                }
            }
        }
    }
}
