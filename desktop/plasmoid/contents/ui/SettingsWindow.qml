// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import QtQuick.Controls as Controls
import org.kde.kirigami as Kirigami

Controls.ApplicationWindow {
    id: window
    objectName: "happyBotSettings"
    required property var session
    readonly property var controlAppearance: SharedUiPreferences.ui || session.ui
    property int category: 0
    readonly property var currentPage: editor.item
    readonly property var navigator: narrow ? dropdown : navigation
    readonly property bool narrow: width < Kirigami.Units.gridUnit * 42
    signal setupRequested(string step)
    signal systemInfoRequested()
    title: qsTr("Happy Bot Settings")
    minimumWidth: Math.min(336, Screen.desktopAvailableWidth)
    minimumHeight: Math.min(300, Screen.desktopAvailableHeight)
    width: Math.min(Kirigami.Units.gridUnit * 56, Screen.desktopAvailableWidth)
    height: Math.min(Kirigami.Units.gridUnit * 40, Screen.desktopAvailableHeight)
    readonly property var sections: [
        {page: "Setup", label: qsTr("Setup"), icon: "tools-wizard"},
        {page: "ChatModels", label: qsTr("Chat Models"), icon: "view-list-details"},
        {page: "Sounds", label: qsTr("Sounds"), icon: "preferences-desktop-sound"},
        {page: "Notifications", label: qsTr("Notifications"), icon: "preferences-desktop-notification"},
        {page: "Appearance", label: qsTr("Appearance"), icon: "preferences-desktop-theme"},
        {page: "KeyboardShortcuts", label: qsTr("Keyboard Shortcuts"), icon: "preferences-desktop-keyboard"},
        {page: "Behavior", label: qsTr("Behaviour"), icon: "preferences-system"},
        {page: "History", label: qsTr("History & Folders"), icon: "folder-open-recent"},
        {page: "Phones", label: qsTr("Phone access"), icon: "smartphone"},
        {page: "Routines", label: qsTr("Routines & Reminders"), icon: "chronometer"},
        {page: "Advanced", label: qsTr("Advanced"), icon: "configure"}
    ]

    function open() {
        SharedUiPreferences.configuredUrl = session.configuredUrl
        SharedUiPreferences.read()
        show()
        requestActivate()
        Qt.callLater(() => narrow ? dropdown.forceActiveFocus() : navigation.forceActiveFocus())
    }

    onVisibleChanged: if (!visible) session.refreshStatus()
    Shortcut { sequence: "Ctrl+W"; onActivated: window.close() }
    Shortcut { sequence: "Escape"; onActivated: window.close() }
    RowLayout {
        anchors.fill: parent
        spacing: 0
        readonly property var controlAppearance: window.controlAppearance
        ListView {
            id: navigation
            objectName: "settingsCategories"
            visible: !window.narrow
            Layout.fillHeight: true
            Layout.preferredWidth: Kirigami.Units.gridUnit * 13
            clip: true
            activeFocusOnTab: true
            keyNavigationEnabled: true
            model: window.sections
            currentIndex: window.category
            onCurrentIndexChanged: if (currentIndex >= 0) window.category = currentIndex
            delegate: ThemedControls.ItemDelegate {
                required property int index
                required property var modelData
                objectName: "settings-" + modelData.page
                text: modelData.label
                icon.name: modelData.icon
                checked: window.category === index
                highlighted: checked && window.controlAppearance?.robot_mascot === false
                width: navigation.width
                onClicked: window.category = index
            }
        }
        Kirigami.Separator {
            visible: navigation.visible
            Layout.fillHeight: true
            Layout.preferredWidth: 1
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0
            AssistantComboBox {
                id: dropdown
                visible: window.narrow
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.smallSpacing
                model: window.sections
                textRole: "label"
                currentIndex: window.category
                onActivated: index => window.category = index
            }
            Kirigami.Heading {
                visible: !window.narrow
                level: 2
                Layout.margins: Kirigami.Units.largeSpacing
                text: window.sections[window.category].label
            }
            Kirigami.Separator { Layout.fillWidth: true }
            Loader {
                id: editor
                objectName: "settingsPage"
                active: window.visible
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.minimumWidth: 0
                Layout.minimumHeight: 0
                source: "Config" + window.sections[window.category].page + ".qml"
                onLoaded: {
                    if (item.openSetup !== undefined) item.openSetup = step => {
                        window.setupRequested(step)
                        window.close()
                    }
                    if (item.openSystemInfo !== undefined) item.openSystemInfo = () => {
                        window.systemInfoRequested()
                        window.close()
                    }
                }
            }
            RowLayout {
                Layout.fillWidth: true
                Layout.margins: Kirigami.Units.largeSpacing
                Item { Layout.fillWidth: true }
                ThemedControls.Button {
                    objectName: "settingsClose"
                    text: qsTr("Close")
                    icon.name: "window-close"
                    onClicked: window.close()
                }
            }
        }
    }
}
