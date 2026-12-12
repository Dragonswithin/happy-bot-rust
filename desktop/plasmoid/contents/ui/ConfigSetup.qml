/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * "Setup" page of the app's settings dialog (contents/config/config.qml):
 * which features are set up, each opening the setup wizard on its step, and
 * the setup check (SetupOverview.qml). Setting things up happens only in the
 * wizard.
 *
 * The settings belong to the daemon: DaemonSettings.qml loads them, shows
 * the status line, and is handed to SetupOverview.qml as its `page`.
 */
ConfigPage {
    id: setup
    property var openSetup: null

    ColumnLayout {
        readonly property var controlAppearance: store.settings?.ui
        spacing: Kirigami.Units.largeSpacing

        DaemonSettings {
            id: store
            Layout.fillWidth: true
        }

        SetupOverview {
            openHere: setup.openSetup
            Layout.fillWidth: true
            visible: store.ready
            page: store
        }
    }
}
