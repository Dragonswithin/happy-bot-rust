/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2

/**
 * Happy Bot's right-click menu (main.qml): on the panel icon and panel bar, the entries a user needs
 * from Plasma's standard widget menu, and on the floating Happy Bot the same entries with Quit.
 *
 * Settings, the setup wizard, a new conversation and Send feedback are the widget's own actions
 * (main.qml's `Plasmoid.contextualActions`, passed as `configureAction`, `wizardAction`,
 * `newChatAction` and `feedbackAction`, each with `text`, `icon.name`, `visible` and `trigger()`), so
 * the menu and Plasma's widget menu always say and do the same. Tasks, and the last entry, are reported for main.qml to carry out:
 * `tasksRequested`, then `quitRequested` ("Quit Happy Bot") when `standalone`, else
 * `removeRequested` ("Remove from panel", after a separator). It is drawn in the window's look
 * through AssistantMenu.qml (`nativeLook`, `accent`).
 *
 * It is its own popup window (`ownWindow`), so it can open beyond a small window such as the floating
 * shortcut. A finger cannot open one: QtWayland shows a popup window only after a mouse button or key press,
 * and one opened from a touch came up empty (seen with a virtual touchscreen, roadmap Phase 27). So main.qml
 * keeps a second instance with `ownWindow` false, shown inside Happy Bot's open window after a held press.
 */
AssistantMenu {
    id: menu

    required property var configureAction
    required property var wizardAction
    required property var newChatAction
    required property var feedbackAction
    property bool standalone: false

    signal tasksRequested()
    signal removeRequested()
    signal quitRequested()

    property bool ownWindow: true
    popupType: ownWindow ? QQC2.Popup.Window : QQC2.Popup.Item

    ThemedControls.MenuItem {
        text: menu.configureAction.text
        icon.name: menu.configureAction.icon.name
        onTriggered: menu.configureAction.trigger()
    }

    ThemedControls.MenuItem {
        text: menu.wizardAction.text
        icon.name: menu.wizardAction.icon.name
        onTriggered: menu.wizardAction.trigger()
    }

    ThemedControls.MenuItem {
        text: Messages.i18n("Tasks")
        icon.name: "view-task"
        onTriggered: menu.tasksRequested()
    }

    ThemedControls.MenuItem {
        text: menu.newChatAction.text
        icon.name: menu.newChatAction.icon.name
        onTriggered: menu.newChatAction.trigger()
    }

    ThemedControls.MenuItem {
        text: menu.feedbackAction.text
        icon.name: menu.feedbackAction.icon.name
        visible: menu.feedbackAction.visible
        onTriggered: menu.feedbackAction.trigger()
    }

    QQC2.MenuSeparator {
        visible: !menu.standalone
    }

    ThemedControls.MenuItem {
        visible: !menu.standalone
        text: Messages.i18n("Remove from panel")
        icon.name: "edit-delete"
        onTriggered: menu.removeRequested()
    }

    ThemedControls.MenuItem {
        visible: menu.standalone
        text: Messages.i18n("Quit Happy Bot")
        icon.name: "application-exit"
        onTriggered: menu.quitRequested()
    }
}
