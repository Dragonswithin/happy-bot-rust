// Drive the ported voice and Read aloud controls against the isolated Rust
// daemon: the hands-free switch's refusal, the system voice's explanation,
// a Piper voice previewed and stopped through ReadAloudButton.qml, and the
// microphone's listen request through AssistantSession.qml. smoke.sh puts
// fake recorders, players and engines first on PATH and model.py answers
// the transcription, so nothing touches real audio devices.
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 700
    height: 1200
    Happy.DaemonSettings { id: store; width: 680 }
    Happy.AssistantSession { id: session }
    Loader {
        id: aloud
        y: 60
        width: 680
        active: store.ready
        sourceComponent: Happy.SetupReadAloud { page: store }
    }
    Loader {
        id: handsFree
        y: 700
        width: 680
        active: store.ready
        sourceComponent: Happy.HandsFreeSetup { page: store }
    }
    AssistantTestCase {
        name: "SpeechControls"
        when: windowShown
        function saved(change) {
            let done = false
            store.save(change, () => done = true)
            tryVerify(() => done, 4000)
        }
        function test_a_handsFreeNeedsVoiceTyping() {
            tryVerify(() => !!handsFree.item && !!handsFree.item.info, 6000)
            compare(handsFree.item.info.on, false)
            compare(handsFree.item.info.installed, false)
            const toggle = findChild(handsFree.item, "handsFree")
            verify(toggle.enabled)
            clickWhenSettled(toggle)
            tryVerify(() => handsFree.item.problem.length > 0, 4000)
            compare(handsFree.item.problem, "Set up voice typing first: it hears what you ask.")
            tryVerify(() => !toggle.checked)
        }
        function test_b_readAloudPreviewAndStop() {
            tryVerify(() => !!aloud.item, 6000)
            const problem = findChild(aloud.item, "systemVoiceProblem")
            tryVerify(() => problem.visible && problem.text.length > 0, 4000)
            verify(!findChild(aloud.item, "useSystemVoice").enabled)
            let installed = null
            store.client.request("GET", "/speech/voices?engine=piper", null, d => installed = d, d => installed = d)
            tryVerify(() => installed !== null)
            compare(installed.voices.length, 1)
            saved(s => { s.voice.speech_engine = "piper"; s.voice.piper_model = installed.voices[0] })
            const ready = findChild(aloud.item, "voiceReadyStatus")
            tryVerify(() => ready.visible)
            const preview = findChild(aloud.item, "previewVoice")
            const button = preview.children[0]
            clickWhenSettled(button)
            tryVerify(() => preview.job.length > 0, 4000)
            tryVerify(() => preview.job === "", 6000)
            compare(preview.failure, "")
            clickWhenSettled(button)
            tryVerify(() => preview.job.length > 0, 4000)
            clickWhenSettled(button)
            tryVerify(() => preview.job === "", 3000)
            compare(preview.failure, "")
        }
        function test_c_microphoneListens() {
            tryVerify(() => session.uiLoaded, 6000)
            const address = store.settings.models.Demo.base_url
            saved(s => { s.voice.enabled = true; s.voice.base_url = address; s.voice.input_engine = "service" })
            let heard = null
            let problem = null
            session.talk(text => heard = text, (message, code) => problem = code + ": " + message)
            verify(session.listening)
            tryVerify(() => heard !== null || problem !== null, 6000)
            compare(problem, null)
            compare(heard, "Hello from the microphone")
            verify(!session.listening)
            let checked = null
            store.client.request("POST", "/voice/check", {voice: {language: "German"}},
                                 d => checked = d, d => checked = d)
            tryVerify(() => checked !== null)
            compare(checked.ok, false)
            compare(checked.code, "invalid")
        }
    }
}
