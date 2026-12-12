/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * Home's quick settings page (the "quick" button, AssistantWelcome.qml; ResultsView.qml shows it
 * while `session.showingQuickSettings`), so the panel's system tray is needed less (the maintainer,
 * 2026-11-30): the computer's state at a glance and one click to change it.
 *
 * - Volume (slider, mute) and screen brightness (slider), sent a moment after the slider stops moving
 *   (`sendDelay`), so dragging does not send every step;
 * - switches for Wi-Fi (with the network in use), Bluetooth, Do Not Disturb and night light;
 * - the power profile and, with more than one, the keyboard layout;
 * - the battery, when there is one;
 * - the power buttons (PowerButtons.qml).
 *
 * The state comes from `GET /quick-settings` (src/happy_bot/quick_settings.py ``read``) when shown and
 * every `REFRESH_MS` while shown, so a change made elsewhere shows too; each change is `POST
 * /quick-settings` and its reply is the new state. Anything the computer does not have (no battery, no
 * adjustable backlight, no Bluetooth adapter) is left out. A refusal shows at the top. `session` is
 * AssistantSession.qml (its `request`).
 */
ColumnLayout {
    id: page
    required property var session
    property color accent: Kirigami.Theme.highlightColor
    property bool nativeLook: false
    property var state: ({})
    property string problem: ""
    property var pending: null  // {setting, value} waiting for `sendDelay`
    property int revision: 0
    property int writes: 0
    readonly property int refreshMs: 5000
    spacing: Kirigami.Units.largeSpacing

    function load() {
        if (!page.visible || page.writes) return;
        const revision = ++page.revision;
        page.session.request("GET", "/quick-settings", null, data => {
            if (revision === page.revision && !sendDelay.running && !volume.pressed && !brightness.pressed)
                page.state = data;
        }, data => {
            if (revision === page.revision)
                page.problem = data?.error || Messages.i18n("The settings could not be read.");
        });
    }
    function change(setting, value) {
        page.problem = "";
        const revision = ++page.revision;
        ++page.writes;
        page.session.request("POST", "/quick-settings", { setting, value }, data => {
            --page.writes;
            if (revision === page.revision) page.state = data;
            else if (!page.writes) page.load();
        }, data => {
            --page.writes;
            if (revision === page.revision)
                page.problem = data?.error || Messages.i18n("That could not be changed.");
            page.load();
        });
    }
    // The sliders follow the computer's state, except while held or while a moved value waits to be sent: a
    // plain `value:` binding would be dropped by the first drag, and the slider would stop following.
    Binding {
        target: volume
        property: "value"
        value: page.state.volume?.percent ?? 0
        when: !volume.pressed && !sendDelay.running
        restoreMode: Binding.RestoreNone
    }
    Binding {
        target: brightness
        property: "value"
        value: page.state.brightness?.percent ?? 1
        when: !brightness.pressed && !sendDelay.running
        restoreMode: Binding.RestoreNone
    }

    function later(setting, value) {
        page.pending = { setting, value };
        sendDelay.restart();
    }

    onVisibleChanged: if (visible) load()
    Component.onCompleted: load()
    Timer {
        interval: page.refreshMs
        repeat: true
        running: page.visible
        onTriggered: page.load()
    }
    Timer {
        id: sendDelay
        interval: 250
        onTriggered: if (page.pending) page.change(page.pending.setting, page.pending.value)
    }

    QQC2.Label {
        objectName: "quickSettingsProblem"
        Layout.fillWidth: true
        visible: page.problem.length > 0
        wrapMode: Text.Wrap
        color: Kirigami.Theme.negativeTextColor
        text: page.problem
    }

    // --- sliders ---------------------------------------------------------------------------------------
    RowLayout {
        visible: !!page.state.volume
        Layout.fillWidth: true
        ThemedControls.ToolButton {
            objectName: "quickMute"
            icon.name: page.state.volume?.muted ? "audio-volume-muted" : "audio-volume-high"
            checkable: true
            checked: page.state.volume?.muted === true
            Accessible.name: checked ? Messages.i18n("Unmute") : Messages.i18n("Mute")
            onClicked: page.change("mute", checked)
        }
        ThemedControls.Slider {
            id: volume
            objectName: "quickVolume"
            Layout.fillWidth: true
            from: 0
            to: 100
            stepSize: 1
            Accessible.name: Messages.i18n("Volume")
            onMoved: page.later("volume", Math.round(value))
        }
        QQC2.Label {
            text: Messages.i18n("%1%", Math.round(volume.value))
            Layout.minimumWidth: Kirigami.Units.gridUnit * 2
        }
    }
    RowLayout {
        visible: !!page.state.brightness
        Layout.fillWidth: true
        Kirigami.Icon {
            source: "brightness-high"
            implicitWidth: Kirigami.Units.iconSizes.smallMedium
            implicitHeight: implicitWidth
            Layout.leftMargin: Kirigami.Units.smallSpacing
            Layout.rightMargin: Kirigami.Units.smallSpacing
        }
        ThemedControls.Slider {
            id: brightness
            objectName: "quickBrightness"
            Layout.fillWidth: true
            from: 1
            to: 100
            stepSize: 1
            Accessible.name: Messages.i18n("Screen brightness")
            onMoved: page.later("brightness", Math.round(value))
        }
        QQC2.Label {
            text: Messages.i18n("%1%", Math.round(brightness.value))
            Layout.minimumWidth: Kirigami.Units.gridUnit * 2
        }
    }

    // --- switches --------------------------------------------------------------------------------------
    ColumnLayout {
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        Repeater {
            model: [
                { setting: "wifi", label: Messages.i18n("Wi-Fi"), icon: "network-wireless",
                  detail: page.state.wifi?.on ? (page.state.wifi.network || Messages.i18n("Not connected")) : "" },
                { setting: "bluetooth", label: Messages.i18n("Bluetooth"), icon: "network-bluetooth", detail: "" },
                { setting: "dnd", label: Messages.i18n("Do Not Disturb"), icon: "notifications-disabled", detail: "" },
                { setting: "night_light", label: Messages.i18n("Night light"), icon: "redshift-status-on", detail: "" }
            ].filter(item => !!page.state[item.setting])
            RowLayout {
                id: toggleRow
                required property var modelData
                // The page's width outright: in the app's popup a delegate row did not stretch by itself, which
                // left each switch right after its label (seen live 2026-11-30).
                Layout.preferredWidth: page.width
                Layout.fillWidth: true
                Kirigami.Icon {
                    source: toggleRow.modelData.icon
                    implicitWidth: Kirigami.Units.iconSizes.smallMedium
                    implicitHeight: implicitWidth
                }
                ColumnLayout {
                    Layout.fillWidth: true  // pushes the switch to the right edge
                    spacing: 0
                    QQC2.Label {
                        Layout.fillWidth: true
                        text: toggleRow.modelData.label
                    }
                    QQC2.Label {
                        visible: text.length > 0
                        text: toggleRow.modelData.detail
                        font: Kirigami.Theme.smallFont
                        opacity: 0.7
                        elide: Text.ElideRight
                        Layout.fillWidth: true
                    }
                }
                ThemedControls.Switch {
                    objectName: "quick-" + toggleRow.modelData.setting
                    checked: page.state[toggleRow.modelData.setting]?.on === true
                    Accessible.name: toggleRow.modelData.label
                    onToggled: page.change(toggleRow.modelData.setting, checked)
                }
            }
        }
    }

    // --- power profile, keyboard, battery --------------------------------------------------------------
    ColumnLayout {
        visible: !!page.state.power_profile
        Layout.fillWidth: true
        spacing: Kirigami.Units.smallSpacing
        QQC2.Label { text: Messages.i18n("Power profile") }
        RowLayout {
            Repeater {
                model: page.state.power_profile?.choices ?? []
                ThemedControls.Button {
                    required property string modelData
                    objectName: "quickProfile-" + modelData
                    checkable: true
                    checked: page.state.power_profile?.current === modelData
                    text: ({ "power-saver": Messages.i18n("Power saver"), "balanced": Messages.i18n("Balanced"),
                             "performance": Messages.i18n("Performance") })[modelData] || modelData
                    onClicked: page.change("power_profile", modelData)
                }
            }
        }
    }
    RowLayout {
        visible: (page.state.keyboard?.layouts?.length ?? 0) > 1
        Layout.fillWidth: true
        QQC2.Label { text: Messages.i18n("Keyboard layout") }
        AssistantComboBox {
            objectName: "quickKeyboard"
            Layout.fillWidth: true
            nativeLook: page.nativeLook
            accent: page.accent
            model: (page.state.keyboard?.layouts ?? []).map(layout => layout.name)
            currentIndex: page.state.keyboard?.current ?? 0
            Accessible.name: Messages.i18n("Keyboard layout")
            onActivated: index => page.change("keyboard", page.state.keyboard.layouts[index].short)
        }
    }
    QQC2.Label {
        objectName: "quickBattery"
        visible: !!page.state.battery
        text: page.state.battery ? Messages.i18n("Battery %1% · %2", page.state.battery.percent, page.state.battery.state) : ""
    }

    Kirigami.Separator { Layout.fillWidth: true }
    PowerButtons {
        Layout.fillWidth: true
        client: page.session
    }
}
