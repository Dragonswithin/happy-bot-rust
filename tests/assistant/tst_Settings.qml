// Open the settings window through the application's entry point (App.qml)
// against the isolated Rust daemon: the narrow and the wide layout, every
// section, readable status texts, changing from the Rivet mascot to Native and
// Orbit and back while the page is open, and the links that leave the window
// for System information and for a setup step.
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    Happy.App { id: app }
    AssistantTestCase {
        name: "SettingsEntry"
        when: windowShown
        function test_settings() {
            tryVerify(() => app.visible && app.session.uiLoaded, 6000)
            const page = app.page
            compare(page.robotStyle, "rivet")
            page.settingsRequested()
            tryVerify(() => page.settingsVisible)
            const dialog = page.settingsWindow
            tryVerify(() => dialog.navigator.activeFocus)
            tryVerify(() => !!findChild(dialog.currentPage, "setupStatus-chat"))
            for (const id of ["chat", "voice"]) {
                const label = findChild(dialog.currentPage, "setupStatus-" + id)
                verify(Happy.Look.contrast(label.color, label.palette.window) >= 4.5)
            }
            dialog.width = 420
            tryVerify(() => dialog.narrow)
            compare(dialog.navigator.currentIndex, 0)
            dialog.width = 1140
            tryVerify(() => !dialog.narrow)
            tryVerify(() => !!findChild(dialog.navigator, "settings-Setup"))
            const setupRow = findChild(dialog.navigator, "settings-Setup")
            verify(setupRow && setupRow.checked)
            verify(!setupRow.highlighted, "The pale mascot selection uses normal text")
            for (let i = 0; i < dialog.sections.length; ++i) {
                dialog.category = i
                const section = dialog.sections[i].page
                tryVerify(() => !!dialog.currentPage, 2400, section)
                tryVerify(() => dialog.currentPage.width > 100 && dialog.currentPage.height > 100)
                wait(140)
            }
            dialog.category = 4
            tryVerify(() => !!findChild(dialog.currentPage, "robot-rivet"))
            const nativeButton = findChild(dialog.currentPage, "robot-wand")
            const rivetButton = findChild(dialog.currentPage, "robot-rivet")
            const animate = findChild(dialog.currentPage, "mascotAnimations")
            tryVerify(() => rivetButton.checked && animate.enabled)
            nativeButton.forceActiveFocus(Qt.TabFocusReason)
            tryCompare(nativeButton, "activeFocus", true)
            clickWhenSettled(nativeButton)
            tryCompare(page, "nativeLook", true)
            verify(nativeButton.checked && !rivetButton.checked)
            verify(!animate.enabled)
            tryVerify(() => findChild(dialog.navigator, "settings-Appearance")?.highlighted === true)
            clickWhenSettled(findChild(dialog.currentPage, "robot-orbit"))
            tryCompare(page, "robotStyle", "orbit")
            verify(!page.nativeLook && animate.enabled)
            compare(page.accent.toString(), "#829de7")
            clickWhenSettled(rivetButton)
            tryCompare(page, "robotStyle", "rivet")
            tryVerify(() => !Happy.SharedUiPreferences.pending.length)
            dialog.category = 3
            tryVerify(() => !!findChild(dialog.currentPage, "openSystemInfo")?.visible)
            verify(!findChild(dialog.currentPage, "configureSensors"))
            clickWhenSettled(findChild(dialog.currentPage, "openSystemInfo"))
            tryVerify(() => page.systemVisible && !page.settingsVisible)
            app.session.closeSystemInfo()
            page.settingsRequested()
            tryVerify(() => page.settingsVisible)
            dialog.category = 0
            tryVerify(() => !!findChild(dialog.currentPage, "openSetupStep-chat")?.visible)
            clickWhenSettled(findChild(dialog.currentPage, "openSetupStep-chat"))
            tryVerify(() => page.firstRunWizardOpen && !page.settingsVisible)
            compare(page.setupStep, "chat")
            wait(350)
            app.close()
        }
    }
}
