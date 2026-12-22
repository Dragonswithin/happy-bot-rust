// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * The "Notifications" settings page: which of the mascot's nudges and sensor
 * warnings appear, and after how long a finished answer is announced. The
 * switches are `/ui` settings, saved one at a time through the daemon; the
 * time belongs to `agent`. The first two sections need the system page's
 * readings, so they are left out where `system` is missing (SharedUiPreferences).
 */
ConfigPage {
    id: page
    property alias client: store.client
    property var openSystemInfo: null
    property bool saving: false
    readonly property int notifyAfter: store.settings?.agent?.notify_after_seconds ?? 60

    function setNudge(key, on) {
        saving = true;
        store.client.request("POST", "/ui", {changes: {[key]: on}}, data => {
            store.settings = Object.assign({}, store.settings, {ui: data.ui});
            store.report(Messages.i18n("Saved."), false);
            page.saving = false;
        }, data => {
            store.report(data.error || Messages.i18n("That could not be saved"), true);
            store.reload();
            page.saving = false;
        });
    }

    function setNotifyAfter(seconds) {
        if (seconds === notifyAfter) return;
        saving = true;
        store.save(settings => settings.agent.notify_after_seconds = seconds,
                   () => page.saving = false, () => page.saving = false);
    }

    ColumnLayout {
        readonly property var controlAppearance: store.settings?.ui
        spacing: Kirigami.Units.largeSpacing
        DaemonSettings { id: store; Layout.fillWidth: true }

        SettingsSection {
            visible: store.ready && !SharedUiPreferences.missing.includes("system")
            enabled: !page.saving
            Layout.fillWidth: true
            appearance: store.settings?.ui
            title: Messages.i18n("System nudges")
            iconName: "preferences-desktop-notification"
            description: Messages.i18n("Choose which conditions Happy Bot flags on its icon and on Home.")

            SetupCheckBox {
                id: master
                objectName: "mascot_nudges"
                text: Messages.i18n("Show helpful nudges")
                checked: store.settings?.ui?.mascot_nudges !== false
                onToggled: page.setNudge(objectName, checked)
            }
            Repeater {
                model: [
                    {key: "nudge_updates", label: Messages.i18n("Software updates available")},
                    {key: "nudge_restart", label: Messages.i18n("Restart needed")},
                    {key: "nudge_battery", label: Messages.i18n("Low battery")},
                    {key: "nudge_disk", label: Messages.i18n("Low disk space")}
                ]
                SetupCheckBox {
                    required property var modelData
                    objectName: modelData.key
                    text: modelData.label
                    Layout.leftMargin: Kirigami.Units.largeSpacing
                    enabled: master.checked
                    checked: store.settings?.ui?.[modelData.key] !== false
                    onToggled: page.setNudge(modelData.key, checked)
                }
            }
        }

        SettingsSection {
            visible: store.ready && !SharedUiPreferences.missing.includes("system")
            enabled: !page.saving
            Layout.fillWidth: true
            appearance: store.settings?.ui
            title: Messages.i18n("Hardware alerts")
            iconName: "speedometer"
            description: Messages.i18n("Show desktop notifications when a sensor or drive reports a problem.")
            SetupCheckBox {
                objectName: "notify_temperature"
                text: Messages.i18n("Temperature alarms and hardware limits")
                checked: store.settings?.ui?.notify_temperature !== false
                onToggled: page.setNudge(objectName, checked)
            }
            SetupCheckBox {
                objectName: "notify_smart"
                text: Messages.i18n("Drive health warnings and new SMART errors")
                checked: store.settings?.ui?.notify_smart !== false
                onToggled: page.setNudge(objectName, checked)
            }
            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: Messages.i18n("Select a reading in System info → Temperatures, Other sensors or Drives to adjust its alerts.")
            }
            ThemedControls.Button {
                objectName: "openSystemInfo"
                visible: !!page.openSystemInfo
                text: Messages.i18n("Open System info")
                icon.name: "speedometer-symbolic"
                onClicked: page.openSystemInfo()
            }
        }

        SettingsSection {
            visible: store.ready
            enabled: !page.saving
            appearance: store.settings?.ui
            Layout.fillWidth: true
            title: Messages.i18n("Completed requests")
            iconName: "preferences-desktop-notification"

            SetupCheckBox {
                id: notifyWhenDone
                objectName: "notifyWhenDone"
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                text: Messages.i18n("Notify me when a long request finishes")
                checked: page.notifyAfter > 0
                // Off is stored as 0 seconds; on again starts from the daemon's default, a minute.
                onToggled: page.setNotifyAfter(checked ? 60 : 0)
            }

            Kirigami.FormLayout {
                Layout.fillWidth: true

                ThemedControls.SpinBox {
                    wheelEnabled: false  // scrolling the page must not change it (KDE's style turns the wheel on)
                    Kirigami.FormData.label: Messages.i18n("After:")
                    visible: notifyWhenDone.checked
                    from: 1
                    to: 3600
                    stepSize: 10
                    value: page.notifyAfter || 60
                    textFromValue: (value, locale) => Messages.i18np("%1 second", "%1 seconds", value)
                    valueFromText: (text, locale) => parseInt(text) || 1
                    onValueModified: page.setNotifyAfter(value)
                }
                NumberPresets {
                    objectName: "notifyAfterPresets"
                    visible: notifyWhenDone.checked
                    values: [[30, Messages.i18n("30 seconds")], [60, Messages.i18n("1 minute")], [300, Messages.i18n("5 minutes")]]
                    onChosen: value => page.setNotifyAfter(value)
                }
            }
        }
    }
}
