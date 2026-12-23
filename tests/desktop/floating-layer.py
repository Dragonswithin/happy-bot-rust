"""Check the floating button in a virtual KWin with two screens.

It rests above ordinary windows, steps back while Settings is open, and stays
when its screen disconnects: KWin closes the button's surface then, and the app
has to show it again on the other screen instead of quitting. KWin's window list
arrives over the fixture bus, because a script's output needs a journal otherwise.
floating-layer.sh starts this on a private bus with a private home.
"""
from contextlib import ExitStack, contextmanager
import fcntl
import json
import os
from pathlib import Path
import subprocess
import sys
import time

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib


NAME = "org.example.HappyBotLayerTest"
DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
build = Path(sys.argv[1])


class Observer(dbus.service.Object):
    rows = None

    @dbus.service.method(NAME, in_signature="s", out_signature="")
    def Report(self, windows):
        self.rows = json.loads(str(windows))


def wait_for(ready, seconds=12):
    loop = GLib.MainContext.default()
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        while loop.pending():
            loop.iteration(False)
        if ready():
            return
        time.sleep(.03)
    raise AssertionError(f"Timed out waiting for {ready}")


@contextmanager
def start(log, *command):
    with open(log, "wb") as output:
        child = subprocess.Popen(command, stdout=output, stderr=output)
        try:
            yield child
        finally:
            child.terminate()
            try:
                child.wait(8)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()


def script(source):
    path = Path("layer.js").resolve()
    path.write_text(source)
    plugin = "happy-bot-stack-test"
    engine = dbus.Interface(bus.get_object("org.kde.KWin", "/Scripting"), "org.kde.kwin.Scripting")
    instance = engine.loadScript(str(path), plugin, signature="ss")
    assert instance >= 0, instance
    try:
        runner = bus.get_object("org.kde.KWin", f"/Scripting/Script{instance}")
        observer.rows = None
        dbus.Interface(runner, "org.kde.kwin.Script").run()
        wait_for(lambda: observer.rows is not None, 3)
        return observer.rows
    finally:
        engine.unloadScript(plugin)


def snapshot(close=False):
    return script(f"""
        const rows = [];
        for (const w of workspace.windowList()) {{
            if (w.pid != {ui.pid} && w.resourceClass != 'happy-bot-ui') continue;
            rows.push({{caption: String(w.caption), layer: w.layer, width: w.width,
                        screen: w.output ? String(w.output.name) : ""}});
            if ({json.dumps(close)} && String(w.caption).includes("Settings")) w.closeWindow();
        }}
        callDBus("{NAME}", "/", "{NAME}", "Report", JSON.stringify(rows));
    """)


def check(label, expected, settings):
    # On a busy computer the app needs more than ten seconds to show itself.
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        rows = snapshot()
        buttons = [w for w in rows if w["width"] < 300 and "Settings" not in w["caption"]]
        dialogs = [w for w in rows if "Settings" in w["caption"]]
        if (len(buttons) == 1 and buttons[0]["layer"] == expected and
                bool(dialogs) == settings and all(w["layer"] > expected for w in dialogs)):
            print(f"{label} layer {expected}", flush=True)
            return
        time.sleep(.2)
    raise AssertionError(f"{label} expected layer {expected}, saw {rows}")


def check_lost_screen():
    """Take away the button's screen, wherever it is, then bring it back."""
    def button():
        rows = [w for w in snapshot() if w["width"] < 300]
        return rows[0]["screen"] if len(rows) == 1 else ""

    def switch(state):
        subprocess.run(["kscreen-doctor", f"output.{lost}.{state}"], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    lost = button()
    assert lost, "the button is on no screen"
    switch("disable")
    try:
        wait_for(lambda: ui.poll() is not None or button() not in ("", lost))
        assert ui.poll() is None, "the app quit with its screen"
    finally:
        switch("enable")
    time.sleep(1)
    assert ui.poll() is None and button(), "the button is gone"
    print("lost-screen button moved and stayed", flush=True)


def update_possible():
    path = Path(os.environ["XDG_RUNTIME_DIR"]) / "happy-bot-rust-update.lock"
    with path.open("a") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return False
        return True


def check_compositor():
    compositor = bus.get_object("org.kde.KWin", "/Compositor")
    active = dbus.Interface(compositor, dbus.PROPERTIES_IFACE).Get("org.kde.kwin.Compositing", "active")
    assert active, "Virtual KWin needs an active compositor. Check render device access."


with ExitStack() as stack:
    observer = Observer(dbus.service.BusName(NAME, bus), "/")
    os.environ["WAYLAND_DISPLAY"] = "hb-layer"
    stack.enter_context(start("kwin.log", "kwin_wayland", "--virtual", "--width", "1280",
                              "--height", "720", "--output-count", "2", "--socket", "hb-layer", "--no-lockscreen"))
    wait_for(lambda: bus.name_has_owner("org.kde.KWin"))
    check_compositor()
    stack.enter_context(start("daemon.log", build / "happy-bot-daemon", "--foreground", "--port", "0"))
    wait_for(lambda: (Path(os.environ["XDG_RUNTIME_DIR"]) / "happy-bot/daemon.json").is_file())
    ui = stack.enter_context(start("ui.log", build / "desktop/libexec/happy-bot-ui", "start"))
    check("start", 3, False)
    # Allow the initial dock animation to finish before we open the window.
    time.sleep(1)
    wait_for(update_possible)
    subprocess.run([build / "happy-bot", "app", "settings"], check=True, stdout=subprocess.DEVNULL)
    check("settings-open", 1, True)
    assert not update_possible(), "an update would close an open editor"
    snapshot(close=True)
    check("settings-closed", 3, False)
    wait_for(update_possible)
    check_lost_screen()
    check("screen-lost", 3, False)
    check_compositor()
    print("PASS floating Happy Bot changes layer on a resting surface and survives a lost screen")
