// SPDX-License-Identifier: MIT
// ToolServerDetails.qml, a tool server's settings on Settings → Advanced: "Load its tools only when needed"
// (`on_demand`) and "Ask before each call" (`approve_each_call`, hidden for a read-only server) show the
// stored values and save a change at once; both follow a switch between a mascot look and Native while the page
// is open and still work afterwards. The settings store is a fake `page`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 900
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: store
        property var stored: ({tool_servers: {gridcraft: {command: "/usr/bin/gridcraft-cli", args: ["mcp"], env: {}, enabled: true,
                                                           read_only: false, tools: null, url: "", headers: {},
                                                           on_demand: true, approve_each_call: false}}})
        property int saves: 0
        function save(mutate) {
            const copy = JSON.parse(JSON.stringify(stored));
            mutate(copy);
            stored = copy;
            saves += 1;
        }
        property var client: ({request: function(method, path, body, ok, fail) { ok({servers: []}); }})
    }

    Item {
        id: holder
        width: parent.width
        height: parent.height
        // The look the page inherits (Look.qml): a mascot accent first, then Native.
        property bool nativeLook: false
        property color accent: "#e0559b"
        HappyBot.ToolServerDetails {
            id: details
            width: parent.width
            page: store
            name: "gridcraft"
            entry: store.stored.tool_servers.gridcraft
        }
    }

    TestCase {
        name: "ToolServerDetails"
        when: windowShown

        function test_on_demand_and_approval_show_and_save() {
            const onDemand = findChild(details, "onDemand");
            const approve = findChild(details, "approveEachCall");
            verify(onDemand.checked && approve.visible && !approve.checked);
            waitForRendering(details);
            mouseClick(onDemand);
            compare(store.stored.tool_servers.gridcraft.on_demand, false);
            mouseClick(findChild(details, "approveEachCall"));
            compare(store.stored.tool_servers.gridcraft.approve_each_call, true);
            store.save(settings => { settings.tool_servers.gridcraft.read_only = true; });
            verify(!findChild(details, "approveEachCall").visible);  // a read-only server never asks
            store.save(settings => { settings.tool_servers.gridcraft.read_only = false; });
        }

        function test_the_switches_follow_the_look_and_still_work() {
            const onDemand = findChild(details, "onDemand");
            compare(onDemand.nativeLook, false);
            holder.nativeLook = true;
            tryCompare(findChild(details, "onDemand"), "nativeLook", true);
            const before = store.stored.tool_servers.gridcraft.on_demand;
            waitForRendering(details);
            mouseClick(findChild(details, "onDemand"));
            compare(store.stored.tool_servers.gridcraft.on_demand, !before);
            holder.nativeLook = false;
            tryCompare(findChild(details, "onDemand"), "nativeLook", false);
        }
    }
}
