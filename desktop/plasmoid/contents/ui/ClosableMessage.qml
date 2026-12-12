/* SPDX-License-Identifier: MIT */
import QtQuick
import org.kde.kirigami as Kirigami

/**
 * A message banner with a small close button (✕) in its top-right corner, in
 * place of a separate "Dismiss" button under it. Used for the settings pages'
 * "Saved." and error banner (DaemonSettings.qml), the chat's attachment
 * warning (AttachmentTray.qml) and System info's message (SystemInfoView.qml).
 *
 * It shows while `shown` is true (by default while `message` has text). The
 * close button belongs to Kirigami's InlineMessage, which hides the banner by
 * setting `visible` itself; the Binding below shows it again for the next
 * message, and closing emits `dismissed` so the owner clears its message.
 * A banner hidden because its page or window closed is not a dismissal.
 * `showCloseButton` can be turned off for a message that cannot be
 * dismissed, such as "Checking attachments…".
 */
Kirigami.InlineMessage {
    id: note
    property string message: ""
    property bool shown: message.length > 0
    signal dismissed()

    text: message
    showCloseButton: true
    Binding on visible { value: note.shown }
    onVisibleChanged: if (!visible && note.shown && (!note.parent || note.parent.visible)) note.dismissed()
}
