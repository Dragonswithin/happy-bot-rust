// SPDX-License-Identifier: MIT
import QtQuick
import QtTest
import "../ui" as Happy

Item {
    width: 960
    height: 800
    Happy.DaemonSettings { id: first; width: 900 }
    Happy.DaemonSettings { id: other; width: 900 }
    Loader {
        id: form
        active: first.ready
        width: 900
        sourceComponent: Happy.SetupBehavior { page: first }
    }
    QtObject {
        id: delayed
        property var client: delayed
        property var settings: ({agent: {remembered_facts: []}, ui: {robot_style: "rivet"}})
        property var last
        function request(method, path, body, success, failure) {
            last = {method, path, success, failure}
        }
    }
    Loader {
        id: facts
        active: false
        width: 900
        sourceComponent: Happy.RememberedFacts { page: delayed; instructionsSaved: true }
    }

    TestCase {
        when: windowShown
        name: "SettingsEdits"

        function test_responseAfterLeavingFacts() {
            facts.active = true
            tryVerify(() => !!facts.item)
            facts.item.refresh()
            const read = delayed.last
            compare(read.method, "GET")
            facts.item.change("add", "", "Late reply")
            const write = delayed.last
            compare(write.method, "POST")
            facts.active = false
            wait(10)
            read.success({facts: []})
            write.success({settings: {agent: {remembered_facts: [{text: "Late reply"}]}}})
            compare(delayed.settings.agent.remembered_facts.length, 0)
        }

        function test_factRapidEditsAndOtherWindow() {
            tryVerify(() => first.ready && other.ready && !!form.item)
            const initial = first.settings.agent
            const steps = findChild(form.item, "maxStepsPresets")
            const timeout = findChild(form.item, "commandTimePresets")
            const entry = findChild(form.item, "rememberedFactEntry")
            verify(!!entry && !!steps && !!timeout)
            entry.text = "I like tea."
            entry.accepted()
            const hasTea = store => store.settings.agent.remembered_facts.some(f => f.text === "I like tea.")
            tryVerify(() => hasTea(first))
            steps.chosen(100)
            timeout.chosen(300)
            tryVerify(() => !first.saving && first.settings.agent.max_steps === 100
                      && first.settings.agent.command_timeout_seconds === 300)
            verify(hasTea(first))

            // An older page can rebase a disjoint edit without losing either choice.
            other.save(s => { s.agent.confirm_plans = !initial.confirm_plans })
            tryVerify(() => !other.saving && other.settings.agent.confirm_plans !== initial.confirm_plans)
            compare(other.settings.agent.max_steps, 100)
            compare(other.settings.agent.command_timeout_seconds, 300)
            verify(hasTea(other))
            other.save(s => { s.agent.max_steps = 20 })
            tryVerify(() => !other.saving && other.settings.agent.max_steps === 20)

            // A conflicting edit of the same field is refused and reloaded.
            let refused = false
            first.save(s => { s.agent.max_steps = 40 }, null, () => { refused = true })
            tryVerify(() => refused && !first.saving)
            compare(first.settings.agent.max_steps, 20)
            verify(first.messageIsError)
            first.save(s => {
                s.agent.max_steps = initial.max_steps
                s.agent.command_timeout_seconds = initial.command_timeout_seconds
                s.agent.confirm_plans = initial.confirm_plans
            })
            tryVerify(() => !first.saving && first.settings.agent.max_steps === initial.max_steps)
            let removed = false
            first.client.request("POST", "/memory", { action: "delete", old: "I like tea." },
                data => { removed = !data.settings.agent.remembered_facts.some(f => f.text === "I like tea.") },
                () => {})
            tryVerify(() => removed)
        }
    }
}
