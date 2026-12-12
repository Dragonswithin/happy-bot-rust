// SPDX-License-Identifier: MIT
import QtQuick

IconActivity {
    id: monitor
    required property var session
    property bool running: true
    signal cleared()
    nudgesEnabled: session.ui.mascot_nudges !== false
    readonly property Timer wait: Timer {
        id: poll
        property string revision: ""
        interval: 1
        running: monitor.running
        onTriggered: monitor.session.request("GET", "/icon/activity?seen=" + revision, null, data => {
            monitor.apply(data)
            if (monitor.session.applyHistoryClears(data)) monitor.cleared()
            poll.revision = data.revision || ""
            poll.interval = 250
            if (monitor.running) poll.restart()
        }, () => {
            monitor.apply({})
            poll.revision = ""
            poll.interval = 5000
            if (monitor.running) poll.restart()
        })
    }
}
