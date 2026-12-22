"""Mock desktop services on a private session bus for the desktop tool contract tests.

Usage: python3 services.py STATE_JSON KWIN_JS

Owns the KWin (scripting, virtual desktops, colour picker), Activity Manager, AT-SPI
(bus launcher, registry and one synthetic accessibility tree), RemoteDesktop portal,
Plasma notification server and screen saver names, and one application's KDE and GTK
actions (``app_actions``, when the test adds them), on the bus named by
DBUS_SESSION_BUS_ADDRESS, which the test points at its own dbus-daemon. Nothing reaches
the user's session. All state lives in STATE_JSON: this process and kwin.js (which runs
real KWin and Plasma scripts) read it before and write it after each call, and the test
reads it back to verify effects independently of the tool replies. Keys sent through the
portal edit the focused editable accessibility node, like typing into a real field.
Prints "ready" once every name is owned; exits when the bus closes.
"""

import json
import os
import subprocess
import sys

import gi

gi.require_version("Gio", "2.0")
from gi.repository import Gio, GLib  # noqa: E402

STATE, KWIN_JS = sys.argv[1], sys.argv[2]
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
ADDRESS = os.environ["DBUS_SESSION_BUS_ADDRESS"]
V = GLib.Variant


def load():
    with open(STATE, encoding="utf-8") as handle:
        return json.load(handle)


def save(state):
    with open(STATE + ".part", "w", encoding="utf-8") as handle:
        json.dump(state, handle, indent=1)
    os.replace(STATE + ".part", STATE)


def record(state, entry):
    state.setdefault("calls", []).append(entry)


XML = """<node>
<interface name="org.kde.kwin.Scripting">
 <method name="loadScript"><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="i" direction="out"/></method>
 <method name="unloadScript"><arg type="s" direction="in"/><arg type="b" direction="out"/></method>
</interface>
<interface name="org.kde.kwin.Script"><method name="run"/></interface>
<interface name="org.kde.KWin.VirtualDesktopManager">
 <property name="desktops" type="a(uss)" access="read"/><property name="current" type="s" access="readwrite"/>
 <method name="createDesktop"><arg type="u" direction="in"/><arg type="s" direction="in"/></method>
 <method name="setDesktopName"><arg type="s" direction="in"/><arg type="s" direction="in"/></method>
 <method name="removeDesktop"><arg type="s" direction="in"/></method>
</interface>
<interface name="org.kde.kwin.ColorPicker"><method name="pick"><arg type="(u)" direction="out"/></method></interface>
<interface name="org.kde.ActivityManager.Activities">
 <method name="ListActivitiesWithInformation"><arg type="a(ssssi)" direction="out"/></method>
 <method name="CurrentActivity"><arg type="s" direction="out"/></method>
 <method name="AddActivity"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
 <method name="SetCurrentActivity"><arg type="s" direction="in"/><arg type="b" direction="out"/></method>
</interface>
<interface name="org.a11y.Bus"><method name="GetAddress"><arg type="s" direction="out"/></method></interface>
<interface name="org.a11y.Status"><property name="IsEnabled" type="b" access="readwrite"/></interface>
<interface name="org.a11y.atspi.Accessible">
 <property name="Name" type="s" access="read"/><property name="Description" type="s" access="read"/>
 <method name="GetChildren"><arg type="a(so)" direction="out"/></method>
 <method name="GetRoleName"><arg type="s" direction="out"/></method>
 <method name="GetState"><arg type="au" direction="out"/></method>
 <method name="GetInterfaces"><arg type="as" direction="out"/></method>
 <method name="GetRelationSet"><arg type="a(ua(so))" direction="out"/></method>
</interface>
<interface name="org.a11y.atspi.Action">
 <property name="NActions" type="i" access="read"/>
 <method name="GetName"><arg type="i" direction="in"/><arg type="s" direction="out"/></method>
 <method name="DoAction"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
</interface>
<interface name="org.a11y.atspi.Text">
 <property name="CharacterCount" type="i" access="read"/>
 <method name="GetText"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="s" direction="out"/></method>
</interface>
<interface name="org.a11y.atspi.EditableText">
 <method name="SetTextContents"><arg type="s" direction="in"/><arg type="b" direction="out"/></method>
</interface>
<interface name="org.a11y.atspi.Component"><method name="GrabFocus"><arg type="b" direction="out"/></method></interface>
<interface name="org.a11y.atspi.Document">
 <method name="GetAttributeValue"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
</interface>
<interface name="org.freedesktop.portal.RemoteDesktop">
 <method name="CreateSession"><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
 <method name="SelectDevices"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
 <method name="Start"><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="o" direction="out"/></method>
 <method name="NotifyKeyboardKeysym"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="in"/></method>
</interface>
<interface name="org.freedesktop.portal.Request"><method name="Close"/></interface>
<interface name="org.kde.NotificationManager">
 <method name="RegisterWatcher"/>
 <method name="InvokeAction"><arg type="u" direction="in"/><arg type="s" direction="in"/></method>
</interface>
<interface name="org.freedesktop.ScreenSaver">
 <method name="GetActive"><arg type="b" direction="out"/></method>
 <method name="GetActiveTime"><arg type="u" direction="out"/></method>
</interface>
<interface name="org.kde.KMainWindow">
 <method name="actions"><arg type="as" direction="out"/></method>
 <method name="actionToolTip"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
 <method name="actionIsEnabled"><arg type="s" direction="in"/><arg type="b" direction="out"/></method>
 <method name="activateAction"><arg type="s" direction="in"/><arg type="b" direction="out"/></method>
</interface>
<interface name="org.gtk.Actions">
 <method name="DescribeAll"><arg type="a{s(bgav)}" direction="out"/></method>
 <method name="Activate"><arg type="s" direction="in"/><arg type="av" direction="in"/><arg type="a{sv}" direction="in"/></method>
</interface>
</node>"""
NODE = Gio.DBusNodeInfo.new_for_xml(XML)
IFACE = {i.name: i for i in NODE.interfaces}
STATE_BITS = {"active": 1, "checkable": 41, "checked": 4, "defunct": 6, "editable": 7, "enabled": 8, "expanded": 10,
              "focusable": 11, "focused": 12, "selected": 23, "sensitive": 24, "showing": 25}
ROOT = "/org/a11y/atspi/accessible/root"
scripts = {}


def nodes(state):
    """Every accessibility node by id, with its parent id."""
    found = {}

    def walk(node, parent):
        found[node["id"]] = (node, parent)
        for child in node.get("children", []):
            walk(child, node["id"])

    for app in state["atspi"]:
        walk(app, None)
    return found


def node_path(node_id):
    return "/org/a11y/atspi/accessible/" + node_id.replace("-", "_")


def node_at(table, path):
    """The id of the node served at ``path``, or None once it left the tree."""
    return next((node_id for node_id in table if node_path(node_id) == path), None)


def reply_ok(inv, signature=None, *values):
    inv.return_value(V(f"({signature})", values) if signature else None)


def kwin_run(script_id):
    path = scripts.get(script_id)
    if not path:
        return
    out = subprocess.run(["node", KWIN_JS, "kwin", STATE, path], capture_output=True, text=True, timeout=10)
    result = json.loads(out.stdout or "{}")
    for call in result.get("calls", []):
        bus.call(call["bus"], call["path"], call["iface"], call["method"],
                 V("(ss)", tuple(str(a) for a in call["args"])), None, Gio.DBusCallFlags.NONE, 3000, None, None)


def press(state, node):
    for effect in node.get("on_press", []):
        kind = effect["kind"]
        if kind == "write_file":
            with open(effect["path"], "w", encoding="utf-8") as handle:
                handle.write(effect["text"])
        elif kind == "select":
            for other, _parent in nodes(state).values():
                if other.get("group") == node.get("group") and other is not node:
                    other["states"] = [s for s in other["states"] if s != "selected"]
            node["states"] = sorted(set(node["states"]) | {"selected"})
            for doc_id, showing in effect.get("documents", {}).items():
                doc = nodes(state)[doc_id][0]
                doc["states"] = sorted(set(doc["states"]) - {"showing"} | ({"showing"} if showing else set()))
        elif kind == "toggle":
            node["states"] = sorted(set(node["states"]) ^ {"checked"})
        elif kind == "remove":
            table = nodes(state)
            for target in effect["ids"]:
                if target in table:
                    parent = table[table[target][1]][0]
                    parent["children"] = [c for c in parent["children"] if c["id"] != target]
    record(state, {"press": node["id"]})


def type_key(state, keysym):
    held = state["portal"].setdefault("held", [])
    table = nodes(state)
    focused = next((n for n, _p in table.values() if "focused" in n.get("states", []) and n.get("editable")), None)
    if keysym in (0xFFE3, 0xFFE1, 0xFFE9, 0xFFEB):
        return
    if 0xFFE3 in held and keysym == ord("a") and focused is not None:
        focused["select_all"] = True
        return
    if keysym > 0xFF00 and keysym < 0x01000000 or held:
        return
    char = chr(keysym & 0xFFFFFF if keysym >= 0x01000000 else keysym)
    if focused is not None:
        if focused.pop("select_all", False):
            focused["text"] = ""
        focused["text"] = (focused.get("text") or "") + char


def on_call(conn, sender, path, iface, method, params, inv):
    state = load()
    args = params.unpack()
    try:
        if iface == "org.kde.kwin.Scripting":
            if method == "loadScript":
                script_id = len(scripts) + 1
                scripts[script_id] = args[0]
                conn.register_object(f"/Scripting/Script{script_id}", IFACE["org.kde.kwin.Script"], on_call)
                return reply_ok(inv, "i", script_id)
            return reply_ok(inv, "b", True)
        if iface == "org.kde.kwin.Script":
            script_id = int(path.rsplit("Script", 1)[1])
            # KWin answers run() at once and runs the script afterwards.
            GLib.idle_add(lambda: kwin_run(script_id) and False)
            return reply_ok(inv)
        if iface == "org.kde.KWin.VirtualDesktopManager":
            record(state, {"desktop": method, "args": list(args)})
            if method == "createDesktop":
                position, name = args
                state["desktops"].insert(position, {"id": f"desk-{len(state['desktops']) + 1}-{name}", "name": name})
            elif method == "setDesktopName":
                next(d for d in state["desktops"] if d["id"] == args[0])["name"] = args[1]
            elif method == "removeDesktop":
                state["desktops"] = [d for d in state["desktops"] if d["id"] != args[0]]
            save(state)
            return reply_ok(inv)
        if iface == "org.kde.kwin.ColorPicker":
            return reply_ok(inv, "(u)", (state["color"],))
        if iface == "org.kde.ActivityManager.Activities":
            acts = state["activities"]
            if method == "ListActivitiesWithInformation":
                return reply_ok(inv, "a(ssssi)", [(a["id"], a["name"], "", "", 2) for a in acts["list"]])
            if method == "CurrentActivity":
                return reply_ok(inv, "s", acts["current"])
            if method == "AddActivity":
                new = {"id": f"act-{len(acts['list']) + 1}", "name": args[0]}
                acts["list"].append(new)
                save(state)
                return reply_ok(inv, "s", new["id"])
            acts["current"] = args[0]
            save(state)
            return reply_ok(inv, "b", True)
        if iface in ("org.kde.KMainWindow", "org.gtk.Actions"):
            return app_action(state, path, method, args, inv)
        if iface == "org.a11y.Bus":
            return reply_ok(inv, "s", ADDRESS)
        if iface.startswith("org.a11y.atspi."):
            return atspi(conn, state, path, iface, method, args, inv)
        if iface == "org.freedesktop.portal.RemoteDesktop":
            return portal(conn, sender, state, method, args, inv)
        if iface == "org.freedesktop.portal.Request":
            return reply_ok(inv)
        if iface == "org.kde.NotificationManager":
            if method == "RegisterWatcher":
                state["notifications"]["watcher"] = sender
                save(state)
                GLib.timeout_add(100, lambda: deliver(sender) and False)
                return reply_ok(inv)
            state["notifications"].setdefault("invoked", []).append(list(args))
            save(state)
            return reply_ok(inv)
        if iface == "org.freedesktop.ScreenSaver":
            saver = state["screensaver"]
            return reply_ok(inv, "b", saver["active"]) if method == "GetActive" else reply_ok(inv, "u", saver["seconds"])
    except Exception as error:  # noqa: BLE001 - report every mock failure to the caller
        return inv.return_dbus_error("org.freedesktop.DBus.Error.Failed", repr(error))
    inv.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", method)


def app_action(state, path, method, args, inv):
    """One application's published actions; ``never`` in its state means it does not answer."""
    actions = state["app_actions"][path]["actions"]
    if method == "actions":
        return reply_ok(inv, "as", list(actions))
    if method == "DescribeAll":
        return reply_ok(inv, "a{s(bgav)}", {
            name: (a["enabled"], a.get("takes", ""), [V("b", a["on"])] if "on" in a else [])
            for name, a in actions.items()})
    action = actions[args[0]]
    if method == "actionToolTip":
        return reply_ok(inv, "s", action["tip"])
    if method == "actionIsEnabled":
        return reply_ok(inv, "b", action["enabled"])
    record(state, {"action": args[0], "value": list(args[1]) if method == "Activate" else []})
    if "on" in action:
        action["on"] = not action["on"]
    save(state)
    if action.get("never"):
        return None
    return reply_ok(inv) if method == "Activate" else reply_ok(inv, "b", True)


def atspi(conn, state, path, iface, method, args, inv):
    table = nodes(state)
    if path == ROOT:
        if method == "GetChildren":
            return reply_ok(inv, "a(so)", [(conn.get_unique_name(), node_path(a["id"])) for a in state["atspi"]])
        if method == "GetRoleName":
            return reply_ok(inv, "s", "desktop frame")
        return reply_ok(inv, "au", [0, 0]) if method == "GetState" else reply_ok(inv, "as", [])
    node_id = node_at(table, path)
    if node_id is None:
        return inv.return_dbus_error("org.freedesktop.DBus.Error.UnknownObject", path)
    node = table[node_id][0]
    if method == "GetChildren":
        return reply_ok(inv, "a(so)", [(conn.get_unique_name(), node_path(c["id"])) for c in node.get("children", [])])
    if method == "GetRoleName":
        return reply_ok(inv, "s", node["role"])
    if method == "GetState":
        bits = 0
        for name in node.get("states", []) + (["editable"] if node.get("editable") else []):
            bits |= 1 << STATE_BITS[name]
        return reply_ok(inv, "au", [bits & 0xFFFFFFFF, bits >> 32])
    if method == "GetInterfaces":
        names = ["Accessible", "Component"]
        names += ["Action"] if node.get("actions") else []
        names += ["Text"] if node.get("text") is not None else []
        names += ["EditableText"] if node.get("editable") else []
        names += ["Document"] if node["role"] == "document web" else []
        return reply_ok(inv, "as", [f"org.a11y.atspi.{n}" for n in names])
    if method == "GetRelationSet":
        rel = [(2, [(conn.get_unique_name(), node_path(node["labelled_by"]))])] if node.get("labelled_by") else []
        return reply_ok(inv, "a(ua(so))", rel)
    if method == "GetName":
        return reply_ok(inv, "s", node["actions"][args[0]])
    if method == "DoAction":
        press(state, node)
        save(state)
        return reply_ok(inv, "b", True)
    if method == "GetText":
        return reply_ok(inv, "s", (node.get("text") or "")[args[0]:args[1]])
    if method == "SetTextContents":
        node["text"] = args[0]
        record(state, {"set_text": node["id"]})
        save(state)
        return reply_ok(inv, "b", True)
    if method == "GrabFocus":
        for other, _parent in table.values():
            other["states"] = [s for s in other.get("states", []) if s != "focused"]
        node["states"] = node["states"] + ["focused"]
        save(state)
        return reply_ok(inv, "b", True)
    if method == "GetAttributeValue":
        return reply_ok(inv, "s", node.get("url", "") if args[0] == "DocURL" else "")
    inv.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", method)


def get_property(conn, sender, path, iface, prop):
    state = load()
    if iface == "org.kde.KWin.VirtualDesktopManager":
        if prop == "desktops":
            return V("a(uss)", [(i, d["id"], d["name"]) for i, d in enumerate(state["desktops"])])
        return V("s", state["current"])
    if iface == "org.a11y.Status":
        return V("b", state.get("a11y_enabled", False))
    table = nodes(state)
    node = table[node_at(table, path)][0] if node_at(table, path) else None
    if node is None:
        return V("s", "") if prop in ("Name", "Description") else V("i", 0)
    if prop == "Name":
        return V("s", node.get("name", ""))
    if prop == "Description":
        return V("s", node.get("description", ""))
    if prop == "NActions":
        return V("i", len(node.get("actions", [])))
    return V("i", len(node.get("text") or ""))


def set_property(conn, sender, path, iface, prop, value):
    state = load()
    if iface == "org.a11y.Status":
        state["a11y_enabled"] = value.unpack()
    else:
        state["current"] = value.unpack()
        record(state, {"desktop": "current", "args": [state["current"]]})
    save(state)
    return True


def respond(sender, request, code, results):
    bus.emit_signal(sender, request, "org.freedesktop.portal.Request", "Response", V("(ua{sv})", (code, results)))
    return False


def portal(conn, sender, state, method, args, inv):
    options = args[-1] if method != "NotifyKeyboardKeysym" else {}
    token = options.get("handle_token", "t")
    request = f"/org/freedesktop/portal/desktop/request/{sender[1:].replace('.', '_')}/{token}"
    data = state["portal"]
    if method == "NotifyKeyboardKeysym":
        _session, _opts, keysym, pressed = args
        held = data.setdefault("held", [])
        if pressed:
            data.setdefault("keys", []).append(keysym)
            type_key(state, keysym)
            if keysym in (0xFFE3, 0xFFE1, 0xFFE9, 0xFFEB):
                held.append(keysym)
        elif keysym in held:
            held.remove(keysym)
        save(state)
        return reply_ok(inv)
    conn.register_object(request, IFACE["org.freedesktop.portal.Request"], on_call)
    results = {}
    code = 0
    if method == "CreateSession":
        results = {"session_handle": V("o", "/org/freedesktop/portal/desktop/session/mock/1")}
    elif method == "Start":
        data["started"] = data.get("started", 0) + 1
        if data["consent"] == "allow":
            results = {"devices": V("u", 1), "restore_token": V("s", "mock-grant")}
        else:
            code = 1
    save(state)
    inv.return_value(V("(o)", (request,)))
    GLib.timeout_add(20, respond, sender, request, code, results)


def deliver(watcher):
    state = load()
    for item in state["notifications"]["pending"]:
        # One at a time, in order, as the notification server sends them.
        bus.call_sync(watcher, "/NotificationWatcher", "org.kde.NotificationWatcher", "Notify",
                      V("(ususssasa{sv}i)", (item["id"], item["app"], 0, "", item["summary"], item["body"],
                                             item["actions"], {k: V("s", v) for k, v in item.get("hints", {}).items()}, -1)),
                      None, Gio.DBusCallFlags.NONE, 3000, None)
    GLib.timeout_add(200, close, watcher)


def close(watcher):
    """Dismiss the notifications marked closed, after their Notify calls were answered."""
    for item in load()["notifications"]["pending"]:
        if item.get("closed"):
            bus.call(watcher, "/NotificationWatcher", "org.kde.NotificationWatcher", "CloseNotification",
                     V("(u)", (item["id"],)), None, Gio.DBusCallFlags.NONE, 3000, None, None)
    return False


def main():
    state = load()
    pid = os.getpid()
    for window in state["kwin"]["windows"]:
        if window.get("pid") == "mock":
            window["pid"] = pid
    state["mock_pid"] = pid
    save(state)
    objects = {
        "/Scripting": ["org.kde.kwin.Scripting"], "/VirtualDesktopManager": ["org.kde.KWin.VirtualDesktopManager"],
        "/ColorPicker": ["org.kde.kwin.ColorPicker"], "/ActivityManager/Activities": ["org.kde.ActivityManager.Activities"],
        "/org/a11y/bus": ["org.a11y.Bus", "org.a11y.Status"], "/org/freedesktop/portal/desktop": ["org.freedesktop.portal.RemoteDesktop"],
        "/org/freedesktop/Notifications": ["org.kde.NotificationManager"], "/ScreenSaver": ["org.freedesktop.ScreenSaver"],
    }
    atspi_ifaces = [n for n in IFACE if n.startswith("org.a11y.atspi.")]
    objects[ROOT] = atspi_ifaces
    for node_id in nodes(state):
        objects[node_path(node_id)] = atspi_ifaces
    for path, published in state.get("app_actions", {}).items():
        objects[path] = [published["iface"]]
    for path, ifaces in objects.items():
        for name in ifaces:
            bus.register_object(path, IFACE[name], on_call, get_property, set_property)
    for name in ("org.kde.KWin", "org.kde.ActivityManager", "org.a11y.Bus", "org.a11y.atspi.Registry",
                 "org.freedesktop.portal.Desktop", "org.freedesktop.Notifications", "org.freedesktop.ScreenSaver"):
        reply = bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "RequestName",
                              V("(su)", (name, 4)), None, Gio.DBusCallFlags.NONE, 3000, None)
        assert reply.unpack()[0] == 1, name
    print("ready", flush=True)
    loop = GLib.MainLoop()
    bus.connect("closed", lambda *_: loop.quit())
    loop.run()


main()
