// Exercise the reference shortcut with the Rust daemon's saved appearance and placement.
import QtQuick
import QtTest
import "../contents/ui" as HappyBot

Item {
    function i18n(message) { return message; }
    function i18np(single, plural, count) { return count === 1 ? single : plural; }
    function i18nc(context, message) { return message; }

    Window {
        id: host
        visible: true
        width: 100
        height: 100
        Loader {
            id: launcher
            sourceComponent: HappyBot.FloatingButton {
                session: HappyBot.AssistantSession { configuredUrl: SessionAddress.url }
                activity: HappyBot.IconActivity {}
                posX: session.ui.floating_x
                posY: session.ui.floating_y
                useRobotMascot: session.ui.robot_mascot
                onClicked: open()
            }
        }
    }

    TestCase {
        name: "RustFloatingShortcut"
        when: windowShown

        function test_recoverWithHiddenHost() {
            const button = launcher.item;
            tryCompare(button.session, "uiLoaded", true);
            compare(button.session.ui.robot_style, "rivet");
            verify(button.docked);
            compare(button.posX, 24);
            compare(button.posY, 100);
            compare(button.dockEdge, "left");
            mouseMove(button.contentItem, -15, -15);
            tryCompare(button, "tabOnly", true);
            const position = button.screenPosition;

            // plasmawindowed hides its host. Simulate Qt hiding the shortcut on display loss.
            host.hide();
            button.hide();
            verify(!button.visible);
            tryCompare(button, "visible", true, 2000);
            verify(!host.visible);
            compare(button.screenPosition, position);
            mouseClick(button.contentItem, button.width / 2, button.height / 2);
            tryCompare(button, "expanded", true);
            verify(!host.visible);
        }
    }
}
