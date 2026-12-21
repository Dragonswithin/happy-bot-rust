/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * "Behaviour" page of the applet's settings dialog (contents/config/config.qml):
 * starting at login, approvals, what the assistant may do, the user's own instructions,
 * limits and the terminal.
 *
 * The settings belong to the daemon, not to Plasma: DaemonSettings.qml loads
 * them, shows the status line and saves each change at once, and is handed
 * to SetupBehavior.qml as their `page`. Starting at login belongs to the daemon's
 * app control instead and has its own section, StartupSettings.qml, shown even
 * before the settings load.
 */
ConfigPage {
    ColumnLayout {
        readonly property var controlAppearance: store.settings?.ui
        spacing: Kirigami.Units.largeSpacing

        DaemonSettings {
            id: store
            Layout.fillWidth: true
        }

        StartupSettings {
            Layout.fillWidth: true
            appearance: store.settings?.ui
        }

        SetupBehavior {
            id: behaviorSection
            Layout.fillWidth: true
            visible: store.ready
            page: store
        }
    }
}
