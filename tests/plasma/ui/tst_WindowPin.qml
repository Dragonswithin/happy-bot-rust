// SPDX-License-Identifier: MIT
// The header's "Pin window" button (ResultsView.qml `windowPinned`): the button shows the real pinned
// state after every click and after the window closes, and in the mascot themes a pinned button looks
// different from one the pointer is merely over (ThemedControls.qml Plate), in both looks.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 800
    height: 600

    function i18n(text, arg) { return arg === undefined ? text : text.replace("%1", arg); }
    function i18np(one, many, count) { return count === 1 ? one : many; }
    function i18nc(context, text) { return text; }

    HappyBot.ResultsView {
        id: view
        session: HappyBot.AssistantSession {
            function request(method, path, body, success, failure) {}
        }
    }

    TestCase {
        name: "WindowPin"
        when: windowShown

        function find(item, name) {
            if (item.objectName === name) return item;
            for (const child of item.children) {
                const match = find(child, name);
                if (match) return match;
            }
            return null;
        }
        function plateOf(button) {
            for (const child of button.children)
                if (child.control === button) return child;
            return null;
        }

        function cleanup() {
            view.windowPinned = false;
            view.useRobotMascot = false;
        }

        function test_pin_follows_clicks_and_closing_data() {
            return [{tag: "mascot", mascot: true}, {tag: "native", mascot: false}];
        }
        function test_pin_follows_clicks_and_closing(look) {
            view.useRobotMascot = look.mascot;
            const pin = find(view, "windowPin");
            verify(pin && pin.visible);
            waitForRendering(pin);
            mouseClick(pin);
            verify(view.windowPinned && pin.checked);
            compare(pin.text, "Unpin window");
            mouseClick(pin);  // the pointer stays over the button afterwards
            verify(!view.windowPinned && !pin.checked);
            compare(pin.text, "Pin window");
            const plate = plateOf(pin);
            verify(!!plate);
            compare(plate.visible, look.mascot);
            pin.forceActiveFocus(Qt.MouseFocusReason);  // a click leaves the button focused
            verify(pin.activeFocus && !pin.visualFocus);
            verify(!plate.emphasized);  // hovered and focused by the click after unpinning: not drawn as pinned
            mouseClick(pin);
            verify(plate.emphasized || !look.mascot);
            view.popupHidden();  // closing the window unpins it
            verify(!view.windowPinned && !pin.checked);
            // Switching looks while pinned keeps the state on the button.
            mouseClick(pin);
            view.useRobotMascot = !look.mascot;
            verify(pin.checked);
            mouseClick(pin);
            verify(!view.windowPinned && !pin.checked);
        }
    }
}
