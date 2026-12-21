// SPDX-License-Identifier: MIT
// ClosableMessage.qml: the banner's own close button (✕, top right) replaces a "Dismiss" button under it.
// Closing clears the owner's message, the next message shows again, and a page that hides is not a dismissal.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 600
    height: 300

    Item {
        id: page
        anchors.fill: parent
        property string message: ""
        HappyBot.ClosableMessage {
            id: note
            width: 400
            message: page.message
            onDismissed: page.message = ""
        }
    }

    TestCase {
        name: "ClosableMessage"
        when: windowShown

        function closeButton(item) {
            for (const child of item.children) {
                if (child.visible && child.icon && child.icon.name === "dialog-close" && typeof child.clicked === "function")
                    return child;
                const found = closeButton(child);
                if (found) return found;
            }
            return null;
        }

        function test_close_clears_the_message_and_the_next_one_shows() {
            verify(!note.visible);
            page.message = "Saved.";
            verify(note.visible && note.showCloseButton);
            const close = closeButton(note);
            verify(!!close, "the banner has its own close button");
            close.clicked();
            verify(!note.visible);
            compare(page.message, "");
            page.message = "Saved.";
            verify(note.visible);
        }

        function test_a_hidden_page_is_not_a_dismissal() {
            page.message = "Saved.";
            page.visible = false;
            compare(page.message, "Saved.");
            page.visible = true;
            verify(note.visible);
            page.message = "";
        }

        function test_a_message_that_cannot_be_dismissed_has_no_close_button() {
            note.showCloseButton = false;
            page.message = "Checking attachments…";
            verify(note.visible && !closeButton(note));
            note.showCloseButton = true;
            page.message = "";
        }
    }
}
