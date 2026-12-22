/*
    SPDX-License-Identifier: MIT
*/

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts

import org.kde.kirigami as Kirigami

/**
 * "Phone access" page of the settings window (SettingsWindow.qml): the switch,
 * pairing and the paired phones.
 *
 * Phone access is not part of the settings file. PhoneSetup.qml reads and changes
 * it through the daemon's `/phones` routes. DaemonSettings.qml is here for its
 * client and the look.
 */
ConfigPage {
    ColumnLayout {
        readonly property var controlAppearance: store.settings?.ui
        spacing: Kirigami.Units.largeSpacing

        DaemonSettings {
            id: store
            Layout.fillWidth: true
        }

        PhoneSetup {
            Layout.fillWidth: true
            visible: store.ready
            page: store
        }
    }
}
