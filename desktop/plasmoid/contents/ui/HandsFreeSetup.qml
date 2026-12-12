/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * Hands-free, inside the Voice typing step (SetupVoice.qml): "Listen for “Hey Happy Bot”" switches the
 * daemon's `voice.hands_free` (src/happy_bot/hands_free.py) through `POST /voice/hands-free`. Switching it
 * on the first time installs the wake word listener (a 48 MB download, wake_word.py) in the background;
 * this panel asks for `GET /voice/hands-free` every `pollMs` while that runs or a conversation goes on,
 * and shows the step, whether it is listening, and "Stop talking" (`POST /voice/hands-free/stop`)
 * during a conversation. It explains what it does with the microphone. `page` is the step's
 * DaemonSettings.qml store; voice typing must be set up, since it hears the request.
 */
ColumnLayout {
    id: panel
    required property var page
    property int pollMs: 1500
    property var info: null  // GET /voice/hands-free
    property string problem: ""
    readonly property bool working: info?.job?.state === "working"
    Layout.fillWidth: true

    function load() {
        page.client.request("GET", "/voice/hands-free", null, data => { panel.info = data; }, data => {});
    }
    function post(path, body) {
        problem = "";
        page.client.request("POST", path, body, data => { panel.info = data; panel.page.reload(); },
                            data => { panel.problem = data?.error || Messages.i18n("That did not work."); panel.load(); });
    }
    Component.onCompleted: load()
    Timer {
        interval: panel.pollMs
        repeat: true
        running: panel.working || !!panel.info?.talking
        onTriggered: panel.load()
    }

    SetupCheckBox {
        objectName: "handsFree"
        text: Messages.i18n("Hands-free: listen for “Hey Happy Bot”")
        checked: !!panel.info?.on || panel.working
        enabled: !!panel.info && !panel.working
        onToggled: panel.post("/voice/hands-free", {on: checked})
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        font: Kirigami.Theme.smallFont
        opacity: 0.8
        text: Messages.i18n("Say “Hey Happy Bot”, then your question; Happy Bot answers aloud and listens for a follow-up. Say “stop” or press the microphone to end. While this is on the microphone stays open and the desktop shows its microphone light, but nothing is kept or sent until the wake phrase is heard, which is recognised on this computer. The first time, a 48 MB listener is downloaded.")
    }
    RowLayout {
        visible: panel.working
        Layout.fillWidth: true
        ThemedControls.ProgressBar { Layout.fillWidth: true; indeterminate: true }
        QQC2.Label { objectName: "handsFreeStep"; text: panel.info?.job?.step || Messages.i18n("Setting up…") }
    }
    QQC2.Label {
        objectName: "handsFreeState"
        visible: !!panel.info?.on && !panel.working
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: panel.info?.talking ? Messages.i18n("Talking with you now.")
            : panel.info?.listening ? Messages.i18n("Listening for “Hey Happy Bot”.")
            : Messages.i18n("Not listening: %1", panel.info?.problem || Messages.i18n("the listener has not started"))
    }
    ThemedControls.Button {
        objectName: "handsFreeStop"
        visible: !!panel.info?.talking
        text: Messages.i18n("Stop talking")
        icon.name: "media-playback-stop"
        onClicked: panel.post("/voice/hands-free/stop", {})
    }
    ClosableMessage {
        objectName: "handsFreeProblem"
        Layout.fillWidth: true
        message: panel.problem || (panel.info?.job?.state === "failed" ? Messages.i18n("Hands-free could not be set up: %1", panel.info.job.error) : "")
        type: Kirigami.MessageType.Error
        onDismissed: panel.problem = ""
    }
}
