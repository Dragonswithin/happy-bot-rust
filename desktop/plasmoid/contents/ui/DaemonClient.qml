// SPDX-License-Identifier: MIT
// One short-lived Rust client per request. No tokens or shell commands in QML.
pragma ComponentBehavior: Bound
import QtQuick
import "HappyBot/Bridge" as Bridge

QtObject {
    id: client
    property string configuredUrl: ""
    property int nextId: 0
    readonly property Bridge.Presentation presentation: Bridge.Presentation {}
    readonly property Component transport: Component {
        Bridge.Request {
            id: pipe
            property var success
            property var failure
            property var progress
            property bool closed: false
            function abort() {
                closed = true
                cancel()
                destroy()
            }
            onFragment: (revision, payload) => {
                if (!closed && progress) progress(JSON.parse(payload))
            }
            onReceived: (revision, payload) => {
                if (closed) return
                closed = true
                let data
                try {
                    data = JSON.parse(payload)
                } catch (error) {
                    data = { ok: false, error: qsTr("Invalid response from the assistant") }
                }
                const callback = data.ok === false ? failure : success
                if (callback) callback(data)
                destroy()
            }
        }
    }
    function start(input, success, failure, progress) {
        input.url = configuredUrl
        const pipe = transport.createObject(client, {success, failure, progress})
        pipe.send(++nextId, JSON.stringify(input))
        return pipe
    }
    function request(method, path, body, onSuccess, onFailure) {
        // Clipboard ownership belongs to the Wayland client with keyboard focus.
        // Route all copies through the same session so recent answers stay in sync.
        if (method === "POST" && path === "/quick/activate"
            && ["copy", "character"].includes(body?.action?.type)) {
            presentation.copyText(body.action.target)
            if (onSuccess) onSuccess({ok: true})
            return null
        }
        // Preserve the shared controller's openLocation contract while
        // keeping the filesystem route restricted to local selections.
        if (method === "POST" && path === "/open" && /^https?:\/\//i.test(body?.location || ""))
            path = "/open/web"
        return start({operation: "request", method, path, body}, onSuccess, onFailure, null)
    }
    function ask(body, progress, finished, failed) {
        return start({operation: "ask", body}, finished, failed, progress)
    }
}
