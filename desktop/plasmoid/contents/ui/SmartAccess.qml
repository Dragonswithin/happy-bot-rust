// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import "messages.js" as Messages
import QtQuick.Layouts
import QtQuick.Controls as QQC2

ColumnLayout {
    id: access
    property var drive: null
    property var drives: drive ? [drive] : []
    required property var client
    signal changed()
    property bool busy: false
    property string feedback: ""
    property var pendingStates: ({})
    function granted(d) { return pendingStates[d.id] ?? !!d.access_granted; }
    readonly property var missing: drives.filter(d => (d.can_grant || d.access_granted || pendingStates[d.id] === false) && !granted(d))
    readonly property bool enabling: missing.length > 0
    readonly property var targets: enabling ? missing : drives.filter(d => granted(d))
    visible: targets.length > 0 || busy || !!feedback
    onDrivesChanged: {
        const next = {};
        for (const d of drives) {
            if (pendingStates[d.id] !== undefined && pendingStates[d.id] !== !!d.access_granted)
                next[d.id] = pendingStates[d.id];
        }
        if (JSON.stringify(next) !== JSON.stringify(pendingStates)) pendingStates = next;
    }
    function finish(ids, enabled, message) {
        const next = Object.assign({}, pendingStates);
        for (const id of ids) next[id] = enabled;
        pendingStates = next;
        busy = false;
        feedback = message;
        changed();
    }
    QQC2.Label {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: access.enabling ? Messages.i18np("Allow read-only SMART checks for %1 drive this session.",
                                      "Allow read-only SMART checks for %1 drives this session.", access.targets.length)
                              : Messages.i18np("Read-only access granted for %1 drive.", "Read-only access granted for %1 drives.", access.targets.length)
    }
    ThemedControls.Button {
        objectName: "smartAccessButton"
        enabled: !access.busy && access.targets.length > 0
        text: access.busy ? Messages.i18n("Updating access…") : access.enabling ? Messages.i18n("Grant access") : Messages.i18n("Revoke access")
        onClicked: {
            const enable = access.enabling;
            const ids = access.targets.map(d => d.id);
            access.busy = true;
            access.feedback = "";
            access.client.request("POST", "/system/smart-access", {drives:ids, enable:enable},
                data => access?.finish(data.changed || ids, enable, ""),
                data => access?.finish(data?.changed || [], enable, data?.error || Messages.i18n("Authorization did not complete.")));
        }
    }
    QQC2.Label {
        Layout.fillWidth: true
        visible: !!access.feedback
        wrapMode: Text.Wrap
        text: access.feedback
    }
}
