"""Exercise exactly the session wire signatures used by Plasma."""
from pathlib import Path
import time
from gi.repository import Gio, GLib

bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
root = Path.home()
service = "io.github.dragonswithin.HappyBot.Runner"


def dbus(method, kind, *args):
    return bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus",
                         "org.freedesktop.DBus", method, GLib.Variant(kind, args),
                         None, Gio.DBusCallFlags.NONE, 3000, None).unpack()[0]


def runner(method, kind, *args):
    return bus.call_sync(service, "/runner", "org.kde.krunner1", method,
                         GLib.Variant(kind, args), None, Gio.DBusCallFlags.NONE, 6000, None)


def matches(text):
    reply = runner("Match", "(s)", text)
    assert reply.get_type_string() == "(a(sssida{sv}))"
    return reply.unpack()[0]


def run(key):
    assert runner("Run", "(ss)", key, "").unpack() == ()


def until(condition):
    for _ in range(150):
        if condition():
            return
        time.sleep(0.03)
    raise AssertionError("Timed out waiting for a desktop effect")


until(lambda: dbus("NameHasOwner", "(s)", service))
assert not matches("6*7")
assert dbus("RequestName", "(su)", "org.kde.krunner", 4) == 1
assert runner("Actions", "()").get_type_string() == "(a(sss))"
assert not matches("42")
old = matches("6*7")[0]
assert old[1] == "= 42" and old[3] == 100 and old[5]["subtext"] == "6*7", old
new = matches("12*7+3")[0]
run(old[0])
run(new[0])
run(new[0])
until(lambda: (root / "copied").exists())
hit = next(r for r in matches("Runner document") if r[2] == "document-open")
runner("Teardown", "()")
runner("SetActivationToken", "(s)", "test-token")
run(hit[0])
until(lambda: (root / "opened").exists())
assert "test-token" in (root / "opened").read_text()
assert str(root / "Documents/Runner document.txt") in (root / "opened").read_text()
answer = matches("Tell me the report number.")[-1]
assert not (root / "notifications").exists()
assert answer[3] == 70 and "Ask" in answer[1]
run(answer[0])
until(lambda: (root / "notifications").exists() and "4242" in (root / "notifications").read_text())
assert (root / "copied").read_text() == "87"
print("PASS KRunner sender, matching, stale and repeated activation, copy, file open and explicit Ask")
