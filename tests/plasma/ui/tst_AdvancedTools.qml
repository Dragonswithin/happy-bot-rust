// SPDX-License-Identifier: MIT
// AdvancedTools.qml, "Find installed tools…" on Settings → Advanced: installed apps with their own AI tools are
// listed by title, added alone or all at once (one import after another), and kept apart from servers set up for
// other AI programs, whose command is shown. A failed import stops "Add all" and leaves the rest to add. The
// buttons follow a switch from a mascot look to Native in the saved settings and work from the keyboard. The daemon is a fake `page.client`.
import QtQuick
import QtTest
import "../plasmoid/io.github.dragonswithin.happybot/contents/ui" as HappyBot

Item {
    width: 700
    height: 1400
    function i18n(text, ...values) { return values.reduce((done, value, n) => done.replace("%" + (n + 1), value), String(text)); }

    QtObject {
        id: store
        property var settings: ({tool_servers: {}, roles: {}, ui: {}})
        property var offered: []
        property var imported: []
        property string refuse: ""
        property string said: ""
        property bool failed: false
        function save(mutate) {}
        function report(text, error) { said = text; failed = error; }
        property var client: ({request: function(method, path, body, ok, fail) {
            if (path === "/tools/scan") {
                ok({servers: store.offered});
            } else if (path === "/tools/import") {
                if (body.name === store.refuse) {
                    fail({error: "The launch settings changed."});
                    return;
                }
                store.imported = store.imported.concat([[body.name, body.launch_id]]);
                const next = JSON.parse(JSON.stringify(store.settings));
                next.tool_servers[body.name] = {command: "x", args: ["mcp"], env: {}, enabled: true, read_only: false,
                                                tools: null, url: "", headers: {}, on_demand: true, approve_each_call: false};
                ok({settings: next});
            } else {
                ok({servers: []});
            }
        }})
    }

    HappyBot.AdvancedTools {
        id: tools
        width: parent.width
        page: store
    }

    TestCase {
        name: "AdvancedTools"
        when: windowShown

        function app(name, title) {
            return {name: name, title: title, icon: "", kind: "app", source: "Installed app", source_path: "/a/" + name + ".desktop",
                    launch_id: "id-" + name, command: "/usr/bin/" + name + "-cli", args: ["mcp"], env_names: []};
        }
        function init() {
            store.settings = {tool_servers: {}, roles: {}, ui: {robot_mascot: true, robot_style: "rivet"}};
            store.imported = [];
            store.refuse = "";
            store.said = "";
            store.offered = [app("deckcraft", "DeckCraft"), app("gridcraft", "GridCraft"), app("wordcraft", "WordCraft"),
                {name: "notes", source: "Other AI", source_path: "/b.json", launch_id: "id-notes", command: "notes-server", args: ["run"], env_names: []}];
            tools.found = [];
            click("findTools");
            tryCompare(tools.foundApps, "length", 3);
        }
        // The surface that draws a themed button's look (ThemedControls.qml).
        function plate(button) {
            return Array.from(button.children).find(item => item.emphasized !== undefined);
        }
        function click(name) {
            const button = findChild(tools, name);
            verify(button && button.visible && button.enabled, name);
            waitForRendering(tools);
            mouseClick(button);
        }

        function test_one_app_is_added_and_leaves_the_list() {
            compare(tools.foundServers.length, 1);
            compare(findChild(tools, "add-gridcraft").Accessible.name, "Add GridCraft");
            click("add-gridcraft");
            compare(store.imported, [["gridcraft", "id-gridcraft"]]);
            compare(store.said, "Added GridCraft.");
            verify("gridcraft" in store.settings.tool_servers);
            compare(tools.foundApps.map(item => item.name), ["deckcraft", "wordcraft"]);
        }
        function test_all_apps_are_added_but_not_other_servers() {
            compare(findChild(tools, "addAllApps").text, "Add all 3 apps");
            click("addAllApps");
            compare(store.imported.map(item => item[0]), ["deckcraft", "gridcraft", "wordcraft"]);
            compare(store.said, "Added 3 apps.");
            compare(tools.foundServers.map(item => item.name), ["notes"]);
            verify(!tools.addingAll && !findChild(tools, "addAllApps").visible);
        }
        function test_a_refused_app_stops_and_can_be_tried_again() {
            store.refuse = "gridcraft";
            click("addAllApps");
            verify(store.failed);
            compare(store.said, "The launch settings changed.");
            compare(tools.foundApps.map(item => item.name), ["gridcraft", "wordcraft"]);
            store.refuse = "";
            click("addAllApps");
            compare(tools.foundApps.length, 0);
        }
        function test_the_buttons_follow_the_look_and_the_keyboard() {
            const all = findChild(tools, "addAllApps");
            const one = findChild(tools, "add-deckcraft");
            verify(!plate(all).nativeLook && !plate(one).nativeLook);
            compare(plate(all).accent, Qt.color("#df926e"));  // Rivet
            store.settings = {tool_servers: {}, roles: {}, ui: {robot_mascot: false}};
            tryVerify(() => plate(all).nativeLook && plate(one).nativeLook);
            all.forceActiveFocus(Qt.TabFocusReason);
            verify(all.activeFocus);
            keyClick(Qt.Key_Space);
            compare(store.imported.length, 3);
        }
    }
}
