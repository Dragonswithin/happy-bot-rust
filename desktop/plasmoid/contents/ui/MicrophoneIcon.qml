/*
    SPDX-License-Identifier: MIT
*/

import QtQuick
import org.kde.kirigami as Kirigami

Item {
    id: icon
    objectName: "themedMicrophone"
    required property color accent
    property bool nativeLook: false
    property bool recording: false
    Accessible.ignored: true

    Kirigami.Icon {
        anchors.fill: parent
        source: icon.recording ? "media-playback-stop-symbolic" : "audio-input-microphone-symbolic"
        fallback: icon.recording ? "media-playback-stop" : "audio-input-microphone"
        isMask: true
        color: icon.recording ? Kirigami.Theme.negativeTextColor
             : icon.nativeLook ? Kirigami.Theme.textColor : Look.iconInk(Kirigami.Theme.textColor, icon.accent)
    }
}
