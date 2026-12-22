/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts

/**
 * The "Behaviour" page's Startup section (ConfigBehavior.qml): whether the
 * Happy Bot app (tray icon and floating Happy Bot) starts at login.
 *
 * The daemon owns the login entry (`GET`/`POST /app` with `autostart`,
 * crates/daemon/src/session/desktop.rs), so this section only reads its state
 * and asks for a change. It reads again every two seconds while shown, so a
 * change made elsewhere, such as an install or the System Settings Autostart
 * page, appears here; a refused change is undone by the next read.
 * `autostart` is the only state it keeps. `appearance` carries the daemon's
 * `ui` settings so the section follows Native mode and the mascot accent.
 */
SettingsSection {
    id: section

    property bool autostart: false

    function read() {
        client.request("GET", "/app", null, data => section.autostart = data.autostart === true, () => {});
    }

    title: Messages.i18n("Startup")
    iconName: "system-run"

    DaemonClient {
        id: client
        configuredUrl: SharedUiPreferences.configuredUrl
    }

    Timer {
        interval: 2000
        repeat: true
        running: section.visible
        triggeredOnStart: true
        onTriggered: section.read()
    }

    SetupCheckBox {
        objectName: "startAtLogin"
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        text: Messages.i18n("Start Happy Bot at login")
        checked: section.autostart
        onToggled: client.request("POST", "/app", { autostart: checked },
                                  data => section.autostart = data.autostart === true, () => section.read())
    }
}
