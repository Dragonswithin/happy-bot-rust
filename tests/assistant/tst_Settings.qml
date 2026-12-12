import QtQuick
import QtTest
import "../ui" as Happy

Item {
    Happy.App { id: app }
    TestCase {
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
            mouseClick(nativeButton)
            tryCompare(page, "nativeLook", true)
            verify(nativeButton.checked && !rivetButton.checked)
            verify(!animate.enabled)
            mouseClick(findChild(dialog.currentPage, "robot-orbit"))
            tryCompare(page, "robotStyle", "orbit")
            verify(!page.nativeLook && animate.enabled)
            compare(page.accent.toString(), "#829de7")
            mouseClick(rivetButton)
            tryCompare(page, "robotStyle", "rivet")
            tryVerify(() => !Happy.SharedUiPreferences.pending.length)
            dialog.category = 0
            tryVerify(() => !!findChild(dialog.currentPage, "openSetupStep-chat")?.visible)
            mouseClick(findChild(dialog.currentPage, "openSetupStep-chat"))
            tryVerify(() => page.firstRunWizardOpen && !page.settingsVisible)
            compare(page.setupStep, "chat")
            wait(350)
            app.close()
        }
    }
}
