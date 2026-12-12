/* SPDX-License-Identifier: MIT */
pragma ComponentBehavior: Bound

import QtQuick
import "messages.js" as Messages
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

/**
 * A play/stop button for something the daemon speaks or plays
 * (src/happy_bot/read_aloud.py `Reader`): by default a passage of text
 * (`POST /speech/read`), or, with `endpoint` and `request`, anything else
 * that starts a reading job, such as a voice's sample (`/speech/sample`). It
 * polls `/speech/status` until the job ends, stops it on a second press, when
 * hidden or when destroyed, and shows why it failed under the button.
 *
 * The daemon plays one thing at a time. Buttons on one page share a
 * `playback` object (a QtObject with an `owner` string): while one plays,
 * the others are greyed out instead of failing, and the playing one stays
 * usable to stop it.
 */
ColumnLayout {
    id: control
    required property var client
    property string passage: ""
    property string endpoint: "/speech/read"
    property var request: ({text: control.passage})
    property string label: Messages.i18n("Read aloud")
    property string stopLabel: Messages.i18n("Stop reading")
    property string job: ""
    property string failure: ""
    property bool pending: false
    property QtObject playback: null  // shared by the page's buttons: `owner` is the button playing now
    readonly property bool blocked: !!playback && playback.owner !== "" && playback.owner !== control.objectName + "@" + control
    onJobChanged: {
        if (!playback) return;
        const me = control.objectName + "@" + control;
        if (job) playback.owner = me;
        else if (playback.owner === me) playback.owner = "";
    }

    function failed(data) {
        pending = false
        job = ""
        failure = data.error || Messages.i18n("Could not read aloud.")
    }
    function stop() {
        if (job && client)
            client.request("POST", "/speech/stop", {job: job}, () => {}, failed)
    }

    onVisibleChanged: if (!visible) stop()
    Component.onDestruction: stop()
    ThemedControls.ToolButton {
        text: control.job ? control.stopLabel : control.label
        icon.name: control.job ? "media-playback-stop" : "audio-speakers-symbolic"
        enabled: !!control.client && !control.pending && !control.blocked
        onClicked: {
            if (control.job) {
                control.stop()
                return
            }
            control.pending = true
            control.failure = ""
            control.client.request("POST", control.endpoint, control.request, data => {
                control.job = data.job
                control.pending = false
                if (!control.visible) control.stop()
                poll.restart()
            }, control.failed)
        }
    }
    Timer {
        id: poll
        interval: 250
        onTriggered: control.client.request("GET", "/speech/status?job=" + control.job, null, data => {
            if (data.playing) poll.restart()
            else {
                control.job = ""
                control.failure = data.error || ""
            }
        }, control.failed)
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: control.failure.length > 0
        text: control.failure
        wrapMode: Text.Wrap
        color: Kirigami.Theme.negativeTextColor
    }
}
