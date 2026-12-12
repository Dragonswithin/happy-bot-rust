/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * "Appearance" page of the Happy Bot app's settings dialog: how Happy Bot
 * looks and behaves, in the app and in the panel widget alike.
 *
 * - Look and feel (the daemon's `ui` settings, src/happy_bot/ui_settings.py):
 *   the mascot or the wand, the floating Happy Bot's look (shortcut size, how faded while
 *   not in use, back to its corner), the popup's size, resetting the start screen (its buttons
 *   are chosen, moved and resized in its own edit mode, StartTiles.qml), mascot motion and sounds.
 *   They are read from `GET /health` and each change is saved
 *   at once with `POST /ui`, so the panel widget, which reads the same
 *   values, always matches the app.
 * - The app itself (`GET /app`, `POST /app`, src/happy_bot/app_control.py):
 *   whether it starts at login, read again every few seconds.
 * - The panel widget's look (`GET`/`POST /panel`, src/happy_bot/panel_widget.py):
 *   the icon or a search bar, and the bar's width. They are that widget's own
 *   Plasma settings, changed at once through the Plasma shell, so Happy Bot
 *   has this one settings dialog; the widget's own page only points here.
 *
 * `cfg_daemonUrl` (no field: the address is found by itself) is only read, so
 * this page talks to the daemon the copy was set up for. The page keeps only
 * what it shows: the values read, the app's state and the panel widgets.
 */
ConfigPage {
    id: page

    readonly property string cfg_daemonUrl: SharedUiPreferences.configuredUrl

    readonly property var ui: SharedUiPreferences.ui
    property bool appAutostart: false
    property var panelWidgets: []  // [{id, search_bar, bar_width, vertical}], from GET /panel
    readonly property bool onPanel: panelWidgets.length > 0
    readonly property bool searchBar: panelWidgets.some(widget => widget.search_bar)
    property string problem: ""

    function save(changes) {
        SharedUiPreferences.save(changes);
    }

    function readPanel() {
        client.request("GET", "/panel", null, data => page.panelWidgets = data.widgets || [], () => page.panelWidgets = []);
    }

    function changePanel(changes) {
        client.request("POST", "/panel", changes, function(data) {
            page.panelWidgets = data.widgets || [];
            page.problem = "";
        }, function(data) {
            page.problem = data.error || Messages.i18n("The panel could not be changed");
            page.readPanel();
        });
    }

    function readApp() {
        client.request("GET", "/app", null, data => page.appAutostart = data.autostart === true, () => {});
    }

    DaemonClient {
        id: client
        configuredUrl: page.cfg_daemonUrl || ""
    }

    Connections {
        target: SharedUiPreferences
        function onProblem(message) { page.problem = message; }
    }

    Component.onCompleted: {
        SharedUiPreferences.read();
        page.readPanel();
    }

    Timer {
        interval: 2000
        repeat: true
        running: true
        triggeredOnStart: true
        onTriggered: page.readApp()
    }

    ColumnLayout {
        spacing: Kirigami.Units.largeSpacing

        Kirigami.InlineMessage {
            Layout.fillWidth: true
            visible: page.problem.length > 0
            type: Kirigami.MessageType.Error
            text: page.problem
        }
        ThemedControls.Button {
            visible: page.problem.length > 0 && page.ui === null
            text: Messages.i18n("Try again")
            icon.name: "view-refresh"
            onClicked: {
                page.problem = "";
                SharedUiPreferences.read();
                page.readPanel();
            }
        }

        SettingsSection {
            Layout.fillWidth: true
            enabled: page.ui !== null
            title: Messages.i18n("Theme")
            iconName: "color-management"
            description: Messages.i18n("Choose a mascot and its colors, or use Native to match your KDE desktop.")
            headerArtwork: GreetingPortrait {
                accent: Look.assistantAccent(page.ui?.robot_mascot ?? true, robotStyle, Kirigami.Theme.highlightColor)
                robotStyle: page.ui?.robot_style ?? "pip"
                iconSource: Look.assistantIcon(page.ui?.robot_mascot ?? true, robotStyle)
                animate: page.ui?.robot_mascot === true && page.ui?.mascot_animations !== false
            }

            RobotPicker {
                Layout.fillWidth: true
                useRobotMascot: page.ui?.robot_mascot ?? true
                robotStyle: page.ui?.robot_style ?? "pip"
                soundsFollowMascot: page.ui?.sounds_follow_mascot ?? true
                onChoiceRequested: changes => page.save(changes)
            }

            SetupCheckBox {
                objectName: "mascotAnimations"
                enabled: page.ui?.robot_mascot === true
                text: Messages.i18n("Animate the robot")
                checked: page.ui !== null && page.ui.mascot_animations !== false
                onToggled: page.save({ mascot_animations: checked })
            }

        }

        SettingsSection {
            Layout.fillWidth: true
            enabled: page.ui !== null
            title: Messages.i18n("Home")
            iconName: "view-grid"
            description: Messages.i18n("Hold any button on Home to edit it: add or hide buttons and the greeting, drag them into place and drag a corner to resize.")

            ThemedControls.Button {
                objectName: "resetStartScreen"
                text: Messages.i18n("Reset Home")
                icon.name: "edit-reset"
                onClicked: page.save({ start_screen: ["files", "web", "calculate", "help", "calendar"],
                                       start_screen_places: {}, start_greeting: true, start_field: true,
                                       start_model_picker: true, start_grid: [4, 4] })
            }
        }

        SettingsSection {
            Layout.fillWidth: true
            enabled: page.ui !== null
            title: Messages.i18n("Floating Happy Bot")
            iconName: "window-keep-above"
            description: Messages.i18n("Drag the button to move it. When docked, hover over or tap the tab at the screen edge; press and hold it for the menu.")

            SetupCheckBox {
                text: Messages.i18n("Start Happy Bot at login")
                checked: page.appAutostart
                onToggled: client.request("POST", "/app", { autostart: checked },
                                          data => page.appAutostart = data.autostart === true, () => page.readApp())
            }

            SetupCheckBox {
                text: Messages.i18n("Dock to screen edge")
                checked: page.ui?.floating_docked === true
                onToggled: page.save({ floating_docked: checked })
            }

            Kirigami.FormLayout {
                Layout.fillWidth: true

                ThemedControls.SpinBox {
                    Kirigami.FormData.label: Messages.i18n("Shortcut size:")
                    Accessible.name: Messages.i18n("Floating shortcut size")
                    wheelEnabled: false
                    from: 50
                    to: 200
                    stepSize: 10
                    value: page.ui?.floating_size ?? 100
                    textFromValue: (number, locale) => Messages.i18n("%1%", number)
                    onValueModified: page.save({ floating_size: value })
                }

                RowLayout {
                    Kirigami.FormData.label: Messages.i18n("Idle opacity:")

                    ThemedControls.Slider {
                        id: floatingOpacity
                        Layout.preferredWidth: Kirigami.Units.gridUnit * 8
                        Accessible.name: Messages.i18n("Idle opacity")
                        from: 15
                        to: 100
                        stepSize: 5
                        value: page.ui !== null ? page.ui.floating_opacity : 40
                        onPressedChanged: if (!pressed) page.save({ floating_opacity: Math.round(value) })
                    }

                    QQC2.Label { text: Messages.i18n("%1%", Math.round(floatingOpacity.value)) }
                }

                ThemedControls.Button {
                    Kirigami.FormData.label: Messages.i18n("Position:")
                    enabled: page.ui !== null && (page.ui.floating_x >= 0 || page.ui.floating_y >= 0)
                    text: Messages.i18n("Return to corner")
                    icon.name: "edit-undo"
                    onClicked: page.save({ floating_x: -1, floating_y: -1 })
                }
            }
        }

        SettingsSection {
            Layout.fillWidth: true
            enabled: page.ui !== null
            title: Messages.i18n("Panel widget")
            iconName: "view-split-left-right"
            description: page.onPanel
                ? Messages.i18n("On a horizontal panel you can type directly into a search bar. Vertical panels always show the icon.")
                : Messages.i18n("To add Happy Bot to your panel, right-click (or press and hold) the panel, choose Add Widgets… and drag Happy Bot onto it.")

            Kirigami.FormLayout {
                Layout.fillWidth: true
                visible: page.onPanel

                ThemedControls.RadioButton {
                    Kirigami.FormData.label: Messages.i18n("Show:")
                    text: Messages.i18n("Happy Bot’s icon")
                    checked: page.onPanel && !page.searchBar
                    onToggled: if (checked) page.changePanel({ search_bar: false })
                }
                ThemedControls.RadioButton {
                    text: Messages.i18n("Search bar")
                    checked: page.searchBar
                    onToggled: if (checked) page.changePanel({ search_bar: true })
                }
                ThemedControls.SpinBox {
                    wheelEnabled: false
                    visible: page.searchBar
                    Kirigami.FormData.label: Messages.i18n("Width in font units:")
                    from: 8
                    to: 60
                    value: page.onPanel ? page.panelWidgets[0].bar_width : 11
                    onValueModified: page.changePanel({ bar_width: value })
                }
            }
        }

        SettingsSection {
            Layout.fillWidth: true
            enabled: page.ui !== null
            title: Messages.i18n("Popup size")
            iconName: "transform-scale"
            description: Messages.i18n("The floating button and panel open the same size popup. Dimensions scale with your desktop font.")

            Kirigami.FormLayout {
                Layout.fillWidth: true

                ThemedControls.SpinBox {
                    wheelEnabled: false
                    Kirigami.FormData.label: Messages.i18n("Width:")
                    from: 20
                    to: 70
                    value: page.ui !== null ? page.ui.popup_width : 30
                    onValueModified: page.save({ popup_width: value })
                }
                ThemedControls.SpinBox {
                    wheelEnabled: false
                    Kirigami.FormData.label: Messages.i18n("Height:")
                    from: 12
                    to: 50
                    value: page.ui !== null ? page.ui.popup_height : 26
                    onValueModified: page.save({ popup_height: value })
                }
            }
        }
    }
}
