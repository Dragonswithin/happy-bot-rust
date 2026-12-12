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
 * The "Routines & Reminders" page's section (ConfigRoutines.qml).
 *
 * Routines: every entry of the daemon's `routines` setting (its meaning is in
 * src/happy_bot/routines.py), each with its request, an optional
 * schedule (systemd calendar syntax), an optional folder to watch, an
 * optional drive label (it runs when that drive is plugged in), an optional
 * network to run on joining, a Bluetooth device to run when it connects
 * (headphones), a monitor to run when it is connected ("any", or part of its
 * name), switches for switching to battery power and logging in (the
 * low-battery condition is set by asking the assistant), a pause
 * switch and Delete; a form adds one. "Add the morning briefing" adds the
 * ready-made briefing routine for the town typed beside it (`GET
 * /routines/briefing?place=`, routines.py) and opens it for editing. Edits are saved when a field is left;
 * the daemon validates the schedule and keeps the routine's timers in step.
 * "Try it" runs the request as a dry run (`happy-bot ask --dry-run
 * --notify`), which only looks things up, and the steps it would take arrive
 * as a desktop notification.
 *
 * Reminders: the reminders and timers that are set (`GET /reminders`), with
 * Cancel (`POST /reminders/cancel`). They are created by asking the
 * assistant; this list is for reviewing and cancelling them.
 *
 * Keeps the reminder list, the open routine editor and the add form. Routines are saved through
 * `page.save` (DaemonSettings.qml).
 */
ColumnLayout {
    id: section
    spacing: Kirigami.Units.largeSpacing

    required property var page

    readonly property var routines: (page.settings && page.settings.routines) || ({})
    readonly property var routineNames: Object.keys(routines).sort()
    property var reminders: []
    property string editingRoutine: ""

    function update(name, key, value) {
        if (section.routines[name] && section.routines[name][key] !== value) {
            section.page.save(function(settings) { settings.routines[name][key] = value; });
        }
    }

    function loadReminders() {
        section.page.client.request("GET", "/reminders", null, function(data) {
            section.reminders = data.reminders || [];
        }, function(data) {
            section.reminders = [];
        });
    }

    function tryRoutine(name) {
        section.page.report(Messages.i18n("Trying %1 as a dry run…", name), false)
        let reply = ""
        section.page.client.ask({message: section.routines[name].request, dry_run: true, ephemeral: true}, event => {
            if (event.type === "text_delta") reply += event.text
            if (event.type === "error") section.page.report(event.message, true)
            if (event.type === "approval_required")
                section.page.client.request("POST", "/approve", {id: event.id, decision: "deny"})
        }, () => {
            if (reply) section.page.report(reply, false)
        }, problem => section.page.report(problem.error, true))
    }

    Component.onCompleted: loadReminders()

    component RoutineField: ThemedControls.TextField {
        required property string routineName
        required property string setting
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        Layout.preferredWidth: Kirigami.Units.gridUnit * 18
        text: (section.routines[routineName] || {})[setting] || ""
        onEditingFinished: section.update(routineName, setting, text.trim())
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: Messages.i18n("Saved routines")
        iconName: "view-list-details"
        description: section.routineNames.length === 0
            ? Messages.i18n("No saved routines yet. Give a request a name below to run it from the search bar.")
            : Messages.i18n("Type a routine’s name in the search bar to run it. Choose Try it for a preview of the steps.")

        Repeater {
            model: section.routineNames

            ColumnLayout {
                id: routine

                required property int index
                required property string modelData
                readonly property var entry: section.routines[modelData] || ({})
                readonly property bool editing: section.editingRoutine === modelData
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                Kirigami.Separator {
                    visible: routine.index > 0
                    Layout.fillWidth: true
                    Layout.topMargin: Kirigami.Units.smallSpacing
                    Layout.bottomMargin: Kirigami.Units.smallSpacing
                }

                RowLayout {
                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing

                    ColumnLayout {
                        Layout.fillWidth: true
                        Layout.minimumWidth: 0
                        spacing: 0

                        QQC2.Label {
                            Layout.fillWidth: true
                            text: routine.modelData
                            wrapMode: Text.Wrap
                            textFormat: Text.PlainText
                            font.weight: Font.DemiBold
                        }

                        QQC2.Label {
                            Layout.fillWidth: true
                            visible: !routine.editing
                            text: routine.entry.request || ""
                            textFormat: Text.PlainText
                            wrapMode: Text.Wrap
                            font: Kirigami.Theme.smallFont
                            opacity: 0.75
                        }
                    }

                    ThemedControls.ToolButton {
                        text: Messages.i18n("Try it")
                        Accessible.name: Messages.i18n("Try %1 as a dry run", routine.modelData)
                        icon.name: "media-playback-start"
                        onClicked: section.tryRoutine(routine.modelData)
                    }

                    ThemedControls.ToolButton {
                        text: Messages.i18n("Edit %1", routine.modelData)
                        icon.name: "document-edit"
                        display: QQC2.AbstractButton.IconOnly
                        AssistantToolTip {
                            text: parent.text
                            visible: parent.hovered || parent.visualFocus
                        }
                        checkable: true
                        checked: routine.editing
                        onClicked: section.editingRoutine = routine.editing ? "" : routine.modelData
                    }
                }

                Kirigami.FormLayout {
                    Layout.fillWidth: true
                    visible: routine.editing

                    RoutineField {
                        routineName: routine.modelData
                        Kirigami.FormData.label: Messages.i18n("Request:")
                        setting: "request"
                        placeholderText: Messages.i18n("What to do")
                    }

                    ThemedControls.Switch {
                        text: Messages.i18n("Run automatically")
                        checked: routine.entry.enabled === true
                        onToggled: section.update(routine.modelData, "enabled", checked)
                    }

                    RoutineField {
                        routineName: routine.modelData
                        Kirigami.FormData.label: Messages.i18n("Schedule:")
                        setting: "schedule"
                        placeholderText: Messages.i18n("e.g. Mon..Fri 08:30")
                    }

                    RoutineField {
                        routineName: routine.modelData
                        Kirigami.FormData.label: Messages.i18n("Watch folder:")
                        setting: "watch_folder"
                        placeholderText: Messages.i18n("e.g. ~/Inbox")
                    }

                    RoutineField {
                        routineName: routine.modelData
                        Kirigami.FormData.label: Messages.i18n("On joining network:")
                        setting: "on_network"
                        placeholderText: Messages.i18n("Network name")
                    }

                    RoutineField {
                        routineName: routine.modelData
                        Kirigami.FormData.label: Messages.i18n("On connecting drive:")
                        setting: "drive_label"
                        placeholderText: Messages.i18n("Drive label")
                    }

                    RoutineField {
                        objectName: "routineDevice"
                        routineName: routine.modelData
                        Kirigami.FormData.label: Messages.i18n("When Bluetooth device connects:")
                        setting: "on_device"
                        placeholderText: Messages.i18n("Part of its name, e.g. headphones")
                    }

                    RoutineField {
                        objectName: "routineDisplay"
                        routineName: routine.modelData
                        Kirigami.FormData.label: Messages.i18n("When a monitor is connected:")
                        setting: "on_display"
                        placeholderText: Messages.i18n("“any”, or part of its name")
                    }

                    ThemedControls.Switch {
                        objectName: "routineOnBattery"
                        text: Messages.i18n("Run on switching to battery power")
                        checked: routine.entry.on_battery_power === true
                        onToggled: section.update(routine.modelData, "on_battery_power", checked)
                    }

                    ThemedControls.Switch {
                        objectName: "routineAtLogin"
                        text: Messages.i18n("Run when I log in")
                        checked: routine.entry.at_login === true
                        onToggled: section.update(routine.modelData, "at_login", checked)
                    }

                    ThemedControls.Button {
                        icon.name: "edit-delete"
                        text: Messages.i18n("Delete routine")
                        onClicked: {
                            const name = routine.modelData;
                            section.page.save(function(settings) { delete settings.routines[name]; });
                        }
                    }
                }
            }
        }
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: Messages.i18n("Morning briefing")
        iconName: "view-calendar-day"
        description: Messages.i18n("A ready-made routine: each morning the weather, your day's calendar, reminders and to-dos, waiting updates and the notifications you missed overnight, as a notification. Change its time and wording after adding it.")

        Kirigami.FormLayout {
            Layout.fillWidth: true
            ThemedControls.TextField {
                id: briefingPlace
                objectName: "briefingPlace"
                Kirigami.FormData.label: Messages.i18n("Your town, for the weather:")
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                Layout.preferredWidth: Kirigami.Units.gridUnit * 18
                placeholderText: Messages.i18n("e.g. Seattle, US")
            }
        }

        ThemedControls.Button {
            objectName: "addBriefing"
            text: Messages.i18n("Add the morning briefing")
            icon.name: "list-add"
            onClicked: section.page.client.request("GET", "/routines/briefing?place="
                                                   + encodeURIComponent(briefingPlace.text.trim()), null, function(data) {
                section.page.save(function(settings) {
                    settings.routines = settings.routines || {};
                    settings.routines[data.name] = data.routine;
                }, function() { section.editingRoutine = data.name; });
            }, function(data) { section.page.report(data.error || Messages.i18n("Could not add the briefing"), true); })
        }
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: Messages.i18n("Add a routine")
        iconName: "list-add"
        description: Messages.i18n("Add a schedule to run the request automatically. Automatic runs skip actions that need approval and send the result in a notification.")

        Kirigami.FormLayout {
            Layout.fillWidth: true

            ThemedControls.TextField {
                id: newName
                Kirigami.FormData.label: Messages.i18n("Name:")
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                Layout.preferredWidth: Kirigami.Units.gridUnit * 18
                placeholderText: Messages.i18n("e.g. start work")
            }

            ThemedControls.TextField {
                id: newRequest
                Kirigami.FormData.label: Messages.i18n("Request:")
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                Layout.preferredWidth: Kirigami.Units.gridUnit * 18
                placeholderText: Messages.i18n("e.g. Open Kate and Konsole side by side")
            }

            ThemedControls.TextField {
                id: newSchedule
                Kirigami.FormData.label: Messages.i18n("Schedule:")
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                Layout.preferredWidth: Kirigami.Units.gridUnit * 18
                placeholderText: Messages.i18n("Optional, e.g. Mon..Fri 08:30")
            }

            ThemedControls.Button {
                text: Messages.i18n("Add routine")
                icon.name: "list-add"
                enabled: newName.text.trim().length > 0 && newRequest.text.trim().length > 0
                    && section.routines[newName.text.trim()] === undefined
                onClicked: {
                    const name = newName.text.trim();
                    const entry = { request: newRequest.text.trim(), schedule: newSchedule.text.trim(), watch_folder: "",
                                    drive_label: "", enabled: true };
                    section.page.save(function(settings) {
                        settings.routines = settings.routines || {};
                        settings.routines[name] = entry;
                    }, function() {
                        newName.text = "";
                        newRequest.text = "";
                        newSchedule.text = "";
                    });
                }
            }
        }
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: Messages.i18n("Reminders")
        iconName: "view-calendar-tasks"
        description: section.reminders.length === 0
            ? Messages.i18n("No upcoming reminders. Ask Happy Bot to set one, for example “Remind me at 4 to call the vet”.")
            : ""

        Repeater {
            model: section.reminders

            RowLayout {
                id: reminderRow

                required property var modelData
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0
                    spacing: 0

                    QQC2.Label {
                        Layout.fillWidth: true
                        text: reminderRow.modelData.text
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                    }

                    QQC2.Label {
                        Layout.fillWidth: true
                        text: reminderRow.modelData.when
                        textFormat: Text.PlainText
                        font: Kirigami.Theme.smallFont
                        wrapMode: Text.Wrap
                        opacity: 0.75
                    }
                }

                ThemedControls.ToolButton {
                    icon.name: "edit-delete"
                    text: Messages.i18n("Cancel this reminder")
                    display: QQC2.AbstractButton.IconOnly
                    AssistantToolTip {
                        text: parent.text
                        visible: parent.hovered || parent.visualFocus
                    }
                    onClicked: section.page.client.request("POST", "/reminders/cancel", { id: reminderRow.modelData.id },
                        function(data) { section.loadReminders(); },
                        function(data) { section.page.report(data.error || Messages.i18n("Could not cancel it"), true); })
                }
            }
        }
    }
}
