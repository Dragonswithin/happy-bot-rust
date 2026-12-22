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

/**
 * The welcome shown in a conversation that has nothing in it yet
 * (ResultsView.qml shows it while the conversation is open and empty), called
 * Home: a greeting with Happy Bot's picture (`assistantIcon`, tinted with `accent`), a line on what
 * it can do, and a few starting points (find a file, search
 * the web, calculate, desktop help, the date and calendar, quick settings, System info, Tasks, Make a
 * picture, and an extra card with Happy Bot's picture), each where the user put it by holding one down
 * (StartTiles.qml's edit mode: `buttons`, `places` and `showGreeting`, the `ui.start_screen`,
 * `ui.start_screen_places` and
 * `ui.start_greeting` settings, reported with `layoutEdited` for saving; the greeting can be hidden there
 * too). "Find a file" emits `findFilesChosen` and "Search the
 * web" `webSearchChosen`, which ResultsView.qml turns into its finders
 * (`AssistantSession.finder`: matching applications, settings and files, or
 * bookmarks, visited websites and web pages, show as the user types);
 * The date and time button shows the time and date (`now`) and emits
 * `calendarChosen`, which opens CalendarView.qml; "Quick settings" emits
 * `quickSettingsChosen`, which opens QuickSettings.qml (with the power
 * buttons, which the start screen leaves out: the maintainer, 2026-11-30).
 * "Calculate" emits `calculateChosen`, which ResultsView.qml turns into the
 * Calculate page (the "calculate" finder: sums, conversions, dates and
 * characters as the user types, nothing else);
 * "System info" emits `systemInfoChosen`, which opens SystemInfoView.qml,
 * "Make a picture" `picturesChosen`, which opens MakePicture.qml, and "Fix
 * selected text" `fixChosen`, the shortcut's page without the shortcut, so a
 * finger can reach it (roadmap Phase 27).
 * What the typed text is (an instant command, answers, matching applications) shows beside the input
 * box, wherever it is (StartMatchPanel.qml, placed by ResultsView.qml), not here.
 * The Help tile opens a screenshot preview and question field. It names the
 * current application when known, or offers Desktop help.
 *
 * With `firstRun` it is instead the setup wizard's first step: a welcome, the
 * theme choice (RobotPicker.qml, reported as `themeChosen`) and "Start
 * setup" (`setupChosen`), without the starting points. `revisitingSetup`
 * (the wizard reopened from the right-click menus or Settings) adds Back,
 * which emits `setupLeft`.
 */
ColumnLayout {
    id: welcome
    objectName: "assistantWelcome"

    required property string assistantIcon
    property string robotStyle: "pip"
    property bool nativeLook: false
    required property color accent
    property bool animateGreeting: false
    // The application Happy Bot was opened from ({app, class, title}), or null.
    property var helpWith: null
    property string helpWithIcon: ""
    readonly property string appName: helpWith && helpWith.app ? helpWith.app : ""
    property bool locatingApplication: false
    property bool needsModel: false
    property bool setupAvailable: false
    property bool revisitingSetup: false
    property bool firstRun: false
    property bool savingTheme: false
    property string themeError: ""
    signal themeChosen(var changes)
    signal setupChosen()
    signal setupLeft()  // Back on a reopened wizard's theme step (`revisitingSetup`)
    signal helpChosen()
    signal findFilesChosen()
    signal webSearchChosen()
    signal calculateChosen()
    signal calendarChosen()
    signal quickSettingsChosen()
    signal systemInfoChosen()
    signal fixChosen()
    signal tasksChosen()
    signal picturesChosen()

    // The start screen's buttons, in the user's order (`ui.start_screen`, src/happy_bot/ui_settings.py).
    property var buttons: ["files", "web", "calculate", "help", "calendar"]
    property var missing: []  // buttons this system has no function for (AssistantSession.missing)
    property date now: new Date()
    Timer {
        interval: 15000
        repeat: true
        running: welcome.visible && welcome.buttons.indexOf("calendar") >= 0
        triggeredOnStart: true
        onTriggered: welcome.now = new Date()
    }
    // Every start screen button, in the default order (StartTiles.qml shows `buttons` of them, sized by
    // `sizes`, and lists the rest in its edit mode). `label` is what the button says, `name` its plain name.
    readonly property var catalog: ["field", "files", "web", "calculate", "help", "calendar", "quick", "tasks", "system",
                                    "pictures", "fix", "mascot"]
        .filter(id => !welcome.missing.includes(id))
        .map(id => {
        switch (id) {
        case "files": return { id, label: Messages.i18n("Find a file"), icon: Look.actionIcon(id, welcome.nativeLook) };
        case "web": return { id, label: Messages.i18n("Search the web"), icon: Look.actionIcon(id, welcome.nativeLook) };
        case "calculate": return { id, label: Messages.i18n("Calculate"), icon: Look.actionIcon(id, welcome.nativeLook) };
        case "quick": return { id, label: Messages.i18n("Quick settings"), icon: Look.actionIcon(id, welcome.nativeLook) };
        // The date and time button shows the time and date itself (`now`, kept current while shown).
        case "calendar": return { id, name: Messages.i18n("Date and calendar"), icon: Look.actionIcon(id, welcome.nativeLook),
                                  label: welcome.now.toLocaleTimeString(Qt.locale(), Locale.ShortFormat) + "\n"
                                      + Qt.formatDate(welcome.now, "ddd d MMM") };
        case "tasks": return { id, label: Messages.i18n("Tasks"), icon: Look.actionIcon(id, welcome.nativeLook) };
        case "pictures": return { id, label: Messages.i18n("Make a picture"), icon: Look.actionIcon(id, welcome.nativeLook) };
        case "system": return { id, label: Messages.i18n("System info"), icon: Look.actionIcon(id, welcome.nativeLook) };
        case "fix": return { id, label: Messages.i18n("Rewrite selected text"),
            description: Messages.i18n("Fix grammar, shorten, translate, or explain text you highlight in another app."),
            icon: Look.actionIcon(id, welcome.nativeLook) };
        // An extra card with Happy Bot's picture, off unless added; it does nothing yet (the maintainer,
        // 2026-11-30).
        case "mascot": return { id, label: "", name: Messages.i18n("Happy Bot"), mascot: true };
        // Home's input box, as a card (ResultsView.qml puts the box into it: `fieldSlot`).
        case "field": return { id, label: "", name: Messages.i18n("Input box"), field: true };
        case "help": return Object.assign({ id, name: Messages.i18n("Help with the current app"), enabled: !welcome.locatingApplication,
            description: welcome.appName ? Messages.i18n("Preview a screenshot of this window, then ask a question.")
                                         : Messages.i18n("Preview a screenshot of your desktop, then ask a question.") },
            welcome.appName
            ? { label: Messages.i18n("Help with %1", welcome.appName), icon: welcome.helpWithIcon || welcome.helpWith["class"], appIcon: true }
            : { label: Messages.i18n("Desktop help"), icon: Look.actionIcon(id, welcome.nativeLook) });
        }
    })
    // Where each button sits on Home's grid (`ui.start_screen_places`) and whether the greeting shows
    // (`ui.start_greeting`); an edit (StartTiles.qml edit mode) reports them with the order for saving.
    property var places: ({})
    property bool showGreeting: true
    property bool showField: true        // the input box as a card on Home (`ui.start_field`)
    property bool showModelPicker: true  // the model choice beside it on Home (`ui.start_model_picker`)
    property var gridSize: [4, 4]        // Home's grid, [columns, rows] (`ui.start_grid`)
    // An edit: {order, cells, greeting, field, modelPicker, grid} (StartTiles.qml `edited`).
    signal layoutEdited(var layout)
    // Where the input box goes on Home while its card is shown and placed, else null.
    readonly property Item fieldSlot: !welcome.firstRun && startTiles.fieldShown && startTiles.fieldPlaced
        ? startTiles.fieldSlot : null
    readonly property bool fieldShown: startTiles.fieldShown
    readonly property bool modelPickerShown: startTiles.modelPicker
    readonly property alias editing: startTiles.editing
    // The width Home has with the window at its set width; the cards are sized for it. `usedWidth` is how
    // much of it the cards use (less when they fill fewer than four columns), for the window to fit.
    property real fullWidth: 0
    property real fieldHeight: 0  // the input box's own height, for its card's row (StartTiles.qml)
    readonly property real usedWidth: startTiles.usedWidth
    readonly property real minimumFullWidth: startTiles.minimumFullWidth
    function stopEditing() { startTiles.stopEditing(); }

    spacing: Kirigami.Units.largeSpacing

    Item {
        id: greeting
        objectName: "startGreeting"
        visible: welcome.firstRun || startTiles.greeting

        readonly property real artworkWidth: Math.min(width * 0.32, Kirigami.Units.gridUnit * 8)
        Layout.fillWidth: true
        readonly property int margin: welcome.firstRun ? Kirigami.Units.largeSpacing * 2 : 0
        implicitHeight: welcome.firstRun
            ? Math.max(Kirigami.Units.gridUnit * 6, intro.implicitHeight + 2 * margin)
            : Math.max(Kirigami.Units.gridUnit * 4.75, intro.implicitHeight)

        PopupControlBackground {
            anchors.fill: parent
            visible: welcome.firstRun
            accent: welcome.accent
            nativeLook: welcome.nativeLook
        }

        ColumnLayout {
            id: intro
            anchors.left: parent.left
            anchors.leftMargin: greeting.margin
            anchors.verticalCenter: parent.verticalCenter
            width: Math.max(1, greeting.width - greeting.artworkWidth - greeting.margin * 2 - Kirigami.Units.largeSpacing)
            spacing: welcome.firstRun ? Kirigami.Units.largeSpacing : Kirigami.Units.smallSpacing

            PlasmaComponents3.Label {
                Layout.fillWidth: true
                text: welcome.firstRun ? Messages.i18n("Welcome to Happy Bot") : Messages.i18n("How can I help?")
                font.pointSize: Kirigami.Theme.defaultFont.pointSize * 1.65
                font.weight: Font.DemiBold
                wrapMode: Text.Wrap
            }

            PlasmaComponents3.Label {
                Layout.fillWidth: true
                visible: welcome.firstRun || !welcome.needsModel
                text: welcome.firstRun
                    ? Messages.i18n("Choose a theme for Happy Bot’s look and sounds.")
                    : Messages.i18n("Find files, explore the web, or get things done on your desktop.")
                opacity: 0.8
                wrapMode: Text.Wrap
            }
        }

        Item {
            anchors.right: parent.right
            anchors.rightMargin: greeting.margin
            anchors.verticalCenter: parent.verticalCenter
            width: greeting.artworkWidth
            height: Math.min(parent.height, width)
            Accessible.ignored: true

            GreetingPortrait {
                anchors.centerIn: parent
                width: Math.min(parent.height, parent.width * 0.85)
                height: width
                iconSource: welcome.assistantIcon
                robotStyle: welcome.robotStyle
                accent: welcome.accent
                animate: welcome.animateGreeting
            }
        }

        // Holding the greeting down starts edit mode too, where × hides it.
        MouseArea {
            anchors.fill: parent
            z: -1
            enabled: !welcome.firstRun && !startTiles.editing
            onPressAndHold: startTiles.startEditing()
        }
        ThemedControls.ToolButton {
            objectName: "startGreetingHide"
            visible: startTiles.editing && !welcome.firstRun
            anchors.top: parent.top
            anchors.right: parent.right
            icon.name: "window-close"
            display: QQC2.AbstractButton.IconOnly
            text: Messages.i18n("Hide the greeting")
            Accessible.name: text
            onClicked: startTiles.hideGreeting()
        }
    }

    Loader {
        Layout.fillWidth: true
        active: welcome.firstRun
        visible: active
        sourceComponent: RobotPicker {
            enabled: welcome.setupAvailable && !welcome.savingTheme
            useRobotMascot: !welcome.nativeLook
            robotStyle: welcome.robotStyle
            showSoundOption: false
            onChoiceRequested: changes => welcome.themeChosen(changes)
        }
    }
    Kirigami.InlineMessage {
        Layout.fillWidth: true
        visible: welcome.firstRun && welcome.themeError !== ""
        type: Kirigami.MessageType.Error
        text: welcome.themeError
    }
    RowLayout {
        visible: welcome.firstRun
        SetupButton {
            objectName: "leaveSetupWelcome"
            visible: welcome.revisitingSetup
            enabled: !welcome.savingTheme
            text: Messages.i18n("Back")
            icon.name: "go-previous"
            onClicked: welcome.setupLeft()
        }
        SetupButton {
            objectName: "startFirstRunSetup"
            enabled: welcome.setupAvailable && !welcome.savingTheme
            primary: true
            text: Messages.i18n("Next")
            icon.name: "go-next"
            onClicked: welcome.setupChosen()
        }
    }

    StartTiles {
        id: startTiles
        // The first-run welcome has no buttons.
        visible: !welcome.firstRun
        Layout.fillWidth: true
        fullWidth: welcome.fullWidth > 0 ? welcome.fullWidth : width
        fieldHeight: welcome.fieldHeight
        catalog: welcome.catalog
        savedOrder: welcome.buttons
        savedCells: welcome.places
        mascotCard: Component {
            Item {
                GreetingPortrait {
                    anchors.centerIn: parent
                    width: Math.min(parent.width, parent.height)
                    height: width
                    iconSource: welcome.assistantIcon
                    robotStyle: welcome.robotStyle
                    accent: welcome.accent
                    animate: welcome.animateGreeting
                }
            }
        }
        savedGreeting: welcome.showGreeting
        savedField: welcome.showField
        savedModelPicker: welcome.showModelPicker
        savedGrid: welcome.gridSize
        accent: welcome.accent
        nativeLook: welcome.nativeLook
        onEdited: layout => welcome.layoutEdited(layout)
        onChosen: id => {
            switch (id) {
            case "help": welcome.helpChosen(); break;
            case "web": welcome.webSearchChosen(); break;
            case "calculate": welcome.calculateChosen(); break;
            case "calendar": welcome.calendarChosen(); break;
            case "quick": welcome.quickSettingsChosen(); break;
            case "tasks": welcome.tasksChosen(); break;
            case "pictures": welcome.picturesChosen(); break;
            case "system": welcome.systemInfoChosen(); break;
            case "fix": welcome.fixChosen(); break;
            default: welcome.findFilesChosen();
            }
        }
    }
}
