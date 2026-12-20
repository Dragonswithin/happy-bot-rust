// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages

// Keep edits above the live delegates. Sampling can reorder the channels
// or remove a row while its change is still being saved.
QtObject {
    id: rules
    required property var session
    required property int driveCount
    property string expanded: ""
    property Item pressedSlider: null
    property var pending: []
    property var errors: ({})
    property var disabledValues: ({})
    signal reveal(Item item)
    signal refreshRequested()

    function latest(key) {
        for (let i = pending.length - 1; i >= 0; --i) {
            if (pending[i].key === key) return pending[i];
        }
        return {rule: session.ui?.sensor_rules?.[key] ?? null, remembered: disabledValues[key] || {}};
    }

    function report(key, text) {
        errors = Object.assign({}, errors, {[key]: text});
    }

    function save(key, rule, remembered) {
        if (!key) return;
        const prior = latest(key);
        report(key, "");
        pending = pending.concat([{key, rule, before: prior.rule, remembered: remembered ?? prior.remembered}]);
        if (pending.length === 1) sendNext();
    }

    function sendNext() {
        const {key, rule, before, remembered} = pending[0];
        session.request("POST", "/ui", {
            changes: {sensor_rules: {[key]: rule}},
            expected_sensor_rules: {[key]: before}
        }, data => {
            if (!rules) return;
            rules.session.ui = data.ui;
            // Only active limits belong in the profile. Keep switched-off
            // values in this window, and discard them if the write fails.
            rules.disabledValues = Object.assign({}, rules.disabledValues, {[key]: remembered});
            rules.pending = rules.pending.slice(1);
            if (rules.pending.length) rules.sendNext();
        }, data => {
            if (!rules) return;
            // Later edits to the same row were based on this failed write.
            rules.pending = rules.pending.filter(edit => edit.key !== key);
            rules.report(key, data?.error || Messages.i18n("These limits could not be saved."));
            rules.session.refreshStatus();
            if (rules.pending.length) rules.sendNext();
        });
    }
}
