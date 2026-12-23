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
 * The "Behaviour" page's section (ConfigBehavior.qml): how the assistant
 * carries out a request.
 *
 * - Approvals: the daemon's `approval_policy`, which actions pause for the
 *   user, and `agent.confirm_plans`, whether multi-step changes start with a
 *   plan to agree to, `agent.local_only` (nothing leaves the computer), and
 *   `agent.app_context`, which AI may see what is read from the application
 *   the user is in: AIs on this computer only, any AI, or none
 *   (src/happy_bot/app_context.py).
 *   The wording mirrors the definition in docs/ROADMAP.md.
 * - Allowed actions: one switch per built-in action group; a group that is
 *   off is stored in `agent.disabled_tool_groups` and never offered to the
 *   model (src/happy_bot/tools/catalog.py). Reading the desktop and
 *   the user's connected tools are not switched here.
 * - Typing into other apps: whether the desktop lets the assistant send
 *   key presses (`GET /typing`), and "Allow…", which shows Plasma's
 *   permission question now (`POST /typing/allow`, src/happy_bot/input_portal.py)
 *   instead of in the middle of a request. `typingAllowed` is the only
 *   state this section keeps, read when it opens.
 * - Extras: `agent.load_plugins` (tools from the user's plugin files,
 *   src/happy_bot/tools/plugins.py) and `agent.serve_tools` (other AI
 *   programs may use the built-in tools through `happy-bot mcp-serve`).
 * - Your instructions: `agent.instructions`, added to the model's
 *   instructions for new conversations. Saved with its own button, since it
 *   is long text; "Restore suggested" puts back the daemon's starting text
 *   (`page.suggestedInstructions`) for the user to review and save.
 * - Limits: `agent.max_steps` and `agent.command_timeout_seconds`.
 * - Terminal: `agent.terminal`, chosen from the supported terminals the
 *   daemon found installed (`page.terminals`), or automatic. A system with
 *   commands but no terminal of Happy Bot's lists `terminal` in
 *   SharedUiPreferences `missing`, one without plugins lists `plugins`.
 *
 * Ranges here mirror the validation in src/happy_bot/settings.py. Apart
 * from `typingAllowed`, the section holds no state of its own; every
 * settings change goes through `page.save`.
 */
ColumnLayout {
    id: section
    spacing: Kirigami.Units.largeSpacing

    required property var page

    readonly property string policy: page.settings ? page.settings.approval_policy : "danger"
    // null until loaded, and from a daemon older than the `agent` settings.
    readonly property var agent: (page.settings && page.settings.agent) || null
    readonly property var disabledGroups: agent ? agent.disabled_tool_groups : []
    readonly property var groups: [
        { name: "windows", label: Messages.i18n("Move, arrange and close windows") },
        { name: "apps", label: Messages.i18n("Start applications") },
        { name: "gui", label: Messages.i18n("Press buttons and type in other applications") },
        { name: "system", label: section.networkOffered ? Messages.i18n("Change sound, network, Bluetooth, displays, appearance and power")
            : Messages.i18n("Change sound and displays, control media players, lock or shut down the computer") },
        { name: "files", label: Messages.i18n("Create, move, write and trash files") },
        { name: "shell", label: section.terminalOffered ? Messages.i18n("Run commands and open a terminal")
            : section.commandsOffered ? Messages.i18n("Run commands")
            : Messages.i18n("See and stop running programs, check the network and open files in the editor") },
        { name: "phone", label: Messages.i18n("Use your phone: ring it, send to it, and what its app or KDE Connect allows") },
        { name: "schedule", label: Messages.i18n("Manage reminders, notes, to-dos, routines, and your calendar, contacts and mail") },
        { name: "notifications", label: Messages.i18n("Read your notifications, open them and press their buttons") },
        { name: "browser", label: Messages.i18n("Use your web browser's tabs, read its page and fill in forms after you approve") },
        { name: "home", label: Messages.i18n("Control your Home Assistant (locks and alarms always ask first)") },
    ].filter(group => ["shell", "system"].includes(group.name) || !SharedUiPreferences.missing.includes(group.name))
    readonly property bool typingOffered: !SharedUiPreferences.missing.includes("gui")
    readonly property bool commandsOffered: !SharedUiPreferences.missing.includes("shell")
    readonly property bool terminalOffered: section.commandsOffered && !SharedUiPreferences.missing.includes("terminal")
    readonly property bool networkOffered: !SharedUiPreferences.missing.includes("network")
    readonly property bool pluginsOffered: !SharedUiPreferences.missing.includes("plugins")

    property bool typingAllowed: false
    property bool askingTyping: false

    function readTyping() {
        section.page.client.request("GET", "/typing", null, data => section.typingAllowed = data.allowed === true, () => {});
    }

    function allowTyping() {
        section.askingTyping = true;
        section.page.client.request("POST", "/typing/allow", {}, function(data) {
            section.askingTyping = false;
            section.typingAllowed = data.allowed === true;
            section.page.report(Messages.i18n("Happy Bot may now type into other apps."), false);
        }, function(data) {
            section.askingTyping = false;
            section.page.report(data.error || Messages.i18n("Typing was not allowed"), true);
        });
    }

    Component.onCompleted: readTyping()

    function setPolicy(value) {
        if (value !== section.policy) {
            section.page.save(function(settings) { settings.approval_policy = value; });
        }
    }

    function setAgent(key, value) {
        if (section.agent && JSON.stringify(section.agent[key]) !== JSON.stringify(value)) {
            section.page.save(function(settings) { settings.agent[key] = value; });
        }
    }

    function setGroup(name, allowed) {
        const others = section.disabledGroups.filter(item => item !== name);
        section.setAgent("disabled_tool_groups", allowed ? others : others.concat([name]));
    }

    component Hint: QQC2.Label {
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.7
    }

    component Choice: ThemedControls.RadioButton {
        id: choice
        Layout.fillWidth: true
        Layout.minimumWidth: 0

        // The desktop style elides radio labels, including the approval policy.
        Binding {
            target: choice.contentItem as Text
            property: "wrapMode"
            value: Text.Wrap
        }
    }

    readonly property QQC2.ButtonGroup approvalChoices: QQC2.ButtonGroup {}
    readonly property QQC2.ButtonGroup appContextChoices: QQC2.ButtonGroup {}

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: Messages.i18n("Approvals")
        iconName: "security-high"
        description: Messages.i18n("Choose when Happy Bot asks before acting. The first option is recommended.")

        Choice {
            text: Messages.i18n("Before destructive actions, uncertain commands, or writable external tools")
            QQC2.ButtonGroup.group: section.approvalChoices
            checked: section.policy === "danger"
            onToggled: if (checked) section.setPolicy("danger")
        }

        Choice {
            text: Messages.i18n("Before any change")
            QQC2.ButtonGroup.group: section.approvalChoices
            checked: section.policy === "changes"
            onToggled: if (checked) section.setPolicy("changes")
        }

        Choice {
            text: Messages.i18n("Before every action, including lookups")
            QQC2.ButtonGroup.group: section.approvalChoices
            checked: section.policy === "everything"
            onToggled: if (checked) section.setPolicy("everything")
        }

        Kirigami.Separator { Layout.fillWidth: true }

        SetupCheckBox {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            text: Messages.i18n("Show me the plan before changing several things")
            checked: section.agent !== null && section.agent.confirm_plans === true
            onToggled: section.setAgent("confirm_plans", checked)
        }
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: Messages.i18n("Privacy")
        iconName: "system-lock-screen"

        SetupCheckBox {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            text: Messages.i18n("Local only")
            checked: section.agent !== null && section.agent.local_only === true
            onToggled: section.setAgent("local_only", checked)
        }

        Hint {
            text: Messages.i18n("Keeps model and speech requests on this computer, turns off web search, and isolates local tool servers from the network.")
        }

        Kirigami.Separator { Layout.fillWidth: true }

        QQC2.Label {
            Layout.fillWidth: true
            text: Messages.i18n("Which models may receive app details and remembered facts?")
            font.weight: Font.DemiBold
            wrapMode: Text.Wrap
        }

        Choice {
            text: Messages.i18n("Only models on this computer")
            QQC2.ButtonGroup.group: section.appContextChoices
            checked: section.agent !== null && (section.agent.app_context || "local") === "local"
            onToggled: if (checked) section.setAgent("app_context", "local")
        }

        Choice {
            text: Messages.i18n("Any model, including online services")
            QQC2.ButtonGroup.group: section.appContextChoices
            checked: section.agent !== null && section.agent.app_context === "any"
            onToggled: if (checked) section.setAgent("app_context", "any")
        }

        Choice {
            text: Messages.i18n("No models")
            QQC2.ButtonGroup.group: section.appContextChoices
            checked: section.agent !== null && section.agent.app_context === "off"
            onToggled: if (checked) section.setAgent("app_context", "off")
        }

        Hint {
            text: Messages.i18n("App details include the name, version and window title. “Help with…” can also include selected text, visible controls and the open file. Models with image access can see the screenshot you preview before sending. Choose “No models” to turn off Help screenshots.")
        }
    }

    RememberedFacts {
        Layout.fillWidth: true
        page: section.page
        instructionsSaved: instructions.text.trim() === section.agent?.instructions
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: Messages.i18n("Allowed actions")
        iconName: "preferences-desktop-accessibility"
        description: Messages.i18n("Choose what Happy Bot can do. It can always read your windows, clipboard and files and use your connected tools.")

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 0

            Repeater {
                model: section.groups

                SetupCheckBox {
                    required property var modelData
                    Layout.fillWidth: true
                    Layout.minimumWidth: 0

                    text: modelData.label
                    checked: section.disabledGroups.indexOf(modelData.name) === -1
                    onToggled: section.setGroup(modelData.name, checked)
                }
            }
        }

        Kirigami.Separator {
            visible: section.typingOffered
            Layout.fillWidth: true
        }

        RowLayout {
            visible: section.typingOffered
            Layout.fillWidth: true
            spacing: Kirigami.Units.smallSpacing

            Kirigami.Icon {
                source: section.typingAllowed ? "checkmark" : "dialog-information"
                Layout.preferredWidth: Kirigami.Units.iconSizes.small
                Layout.preferredHeight: Kirigami.Units.iconSizes.small
            }

            QQC2.Label {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: section.typingAllowed ? Messages.i18n("Keyboard control allowed") : Messages.i18n("Keyboard control needs permission")
            }

            ThemedControls.Button {
                visible: !section.typingAllowed
                text: section.askingTyping ? Messages.i18n("Waiting…") : Messages.i18n("Allow…")
                highlighted: true
                enabled: !section.askingTyping
                onClicked: section.allowTyping()
            }
        }

        Hint {
            visible: section.typingOffered && !section.typingAllowed
            text: Messages.i18n("Choose Allow to open Plasma’s keyboard permission dialog.")
        }
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: Messages.i18n("Your instructions")
        iconName: "document-edit"
        description: Messages.i18n("Write one preference per line. Saved instructions apply to subsequent requests and follow your approval settings.")

        // It grows with its text rather than scrolling inside the scrolling page, where a finger's swipe would
        // be caught by the box (roadmap Phase 27).
        ThemedControls.TextArea {
            id: instructions
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            Layout.minimumHeight: Kirigami.Units.gridUnit * 5
            Accessible.name: Messages.i18n("Your instructions")
            wrapMode: TextEdit.Wrap
            placeholderText: Messages.i18n("For example, “Answer in German” or “Use Kate to edit files”.")
            text: section.agent ? section.agent.instructions : ""
        }

        QQC2.Label {
            text: Messages.i18n("%1 of 4000 characters", instructions.text.length)
            font: Kirigami.Theme.smallFont
            color: instructions.text.length > 4000 ? Kirigami.Theme.negativeTextColor : Kirigami.Theme.textColor
            opacity: 0.7
        }

        GridLayout {
            Layout.fillWidth: true
            columns: width >= Kirigami.Units.gridUnit * 17 ? 2 : 1
            columnSpacing: Kirigami.Units.smallSpacing
            rowSpacing: Kirigami.Units.smallSpacing

            ThemedControls.Button {
                text: Messages.i18n("Save instructions")
                icon.name: "document-save"
                enabled: section.agent !== null && instructions.text.trim() !== section.agent.instructions
                    && instructions.text.length <= 4000
                onClicked: section.setAgent("instructions", instructions.text.trim())
            }

            ThemedControls.Button {
                text: Messages.i18n("Restore suggested")
                icon.name: "edit-undo"
                enabled: (section.page.suggestedInstructions || "").length > 0
                    && instructions.text !== section.page.suggestedInstructions
                onClicked: instructions.text = section.page.suggestedInstructions
            }
        }

        Hint {
            text: Messages.i18n("Restore suggested fills the box with the original instructions for you to review before saving.")
        }
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: section.terminalOffered ? Messages.i18n("Request limits and terminal") : Messages.i18n("Request limits")
        iconName: section.terminalOffered ? "utilities-terminal" : "configure"

        Kirigami.FormLayout {
            Layout.fillWidth: true

            ThemedControls.SpinBox {
                id: maxStepsBox
                wheelEnabled: false  // scrolling the page must not change it (KDE's style turns the wheel on)
                Kirigami.FormData.label: Messages.i18n("Steps per request:")
                from: 5
                to: 200
                value: section.agent ? section.agent.max_steps : 40
                onValueModified: section.setAgent("max_steps", value)
            }
            NumberPresets {
                objectName: "maxStepsPresets"
                values: [[20, "20"], [40, "40"], [100, "100"]]
                onChosen: value => { maxStepsBox.value = value; section.setAgent("max_steps", value); }
            }

            Hint {
                text: Messages.i18n("Each step is one model call. Tasks in other applications can take several steps each.")
            }

            ThemedControls.SpinBox {
                id: commandTimeBox
                visible: section.commandsOffered
                wheelEnabled: false  // scrolling the page must not change it (KDE's style turns the wheel on)
                Kirigami.FormData.label: Messages.i18n("Commands may run for:")
                from: 5
                to: 1800
                stepSize: 5
                value: section.agent ? section.agent.command_timeout_seconds : 60
                textFromValue: (value, locale) => Messages.i18np("%1 second", "%1 seconds", value)
                valueFromText: (text, locale) => parseInt(text) || 5
                onValueModified: section.setAgent("command_timeout_seconds", value)
            }
            NumberPresets {
                objectName: "commandTimePresets"
                visible: section.commandsOffered
                values: [[60, Messages.i18n("1 minute")], [300, Messages.i18n("5 minutes")], [1800, Messages.i18n("30 minutes")]]
                onChosen: value => { commandTimeBox.value = value; section.setAgent("command_timeout_seconds", value); }
            }

            Hint {
                visible: section.commandsOffered
                text: section.terminalOffered
                    ? Messages.i18n("A command can request more time. Installs run in the terminal with no time limit.")
                    : Messages.i18n("A command can request more time.")
            }

            AssistantComboBox {
                id: terminal
                objectName: "terminalChoice"
                visible: section.terminalOffered
                Kirigami.FormData.label: Messages.i18n("Open commands in:")
                Layout.minimumWidth: Kirigami.Units.gridUnit * 12
                readonly property var choices: {
                    const installed = section.page.terminals.slice();
                    const chosen = section.agent ? section.agent.terminal : "";
                    if (chosen && installed.indexOf(chosen) === -1) {
                        installed.push(chosen);
                    }
                    return [""].concat(installed);
                }
                model: choices.map(name => name === "" ? Messages.i18n("System default") : name)
                currentIndex: choices.indexOf(section.agent ? section.agent.terminal : "")
                onActivated: index => section.setAgent("terminal", terminal.choices[index])
            }

            Hint {
                visible: section.terminalOffered
                text: Messages.i18n("Installs and anything that asks for your password open here, so you can watch and type.")
            }
        }
    }

    SettingsSection {
        appearance: section.page.settings?.ui
        Layout.fillWidth: true
        title: section.pluginsOffered ? Messages.i18n("Tool sharing and plugins") : Messages.i18n("Tool sharing")
        iconName: "plugins"

        SetupCheckBox {
            objectName: "loadPlugins"
            visible: section.pluginsOffered
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            text: Messages.i18n("Load my own tools from the plugins folder")
            checked: section.agent !== null && section.agent.load_plugins === true
            onToggled: section.setAgent("load_plugins", checked)
        }

        SetupCheckBox {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            text: Messages.i18n("Share tools with other AI programs on this computer")
            checked: section.agent !== null && section.agent.serve_tools === true
            onToggled: section.setAgent("serve_tools", checked)
        }

        Hint {
            text: section.pluginsOffered
                ? Messages.i18n("Put Python plugins in ~/.config/happy-bot/plugins. Other programs connect with happy-bot mcp-serve and can only run tools that don’t require approval.")
                : Messages.i18n("Other programs connect with happy-bot mcp-serve and can only run tools that don’t require approval.")
        }
    }
}
