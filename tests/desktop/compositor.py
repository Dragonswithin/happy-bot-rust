"""Launch the search window on another Wayland compositor and check it works there.

Run by tests/desktop/compositors.sh inside a container, after run.sh has staged
the throwaway home, documents, opener and configuration (as for wayland.py).
The argument names the compositor:

- ``mutter``: GNOME's compositor, headless with a virtual monitor;
- ``cosmic``: cosmic-comp, nested in a headless Sway;
- ``hyprland``: Hyprland, nested in a virtual KWin (its nested backend needs
  GPU buffers the headless Sway does not offer, so the container needs the
  host's render node);
- ``sway``: Sway itself, for comparison.

Each run starts the session daemon and ``happy-bot app``, and requires the
app's own Wayland trace to show its window configured and drawn. Where the
compositor accepts typed keys, it also types "tax return", Down and Enter
and requires the second document to open, then checks that the configured
model was never contacted. wlroots compositors and cosmic-comp take keys from
``wtype`` (the virtual keyboard protocol); Mutter, which has no such protocol,
takes them through its own remote desktop D-Bus interface (one session held
open by this process, via PyGObject). The output says which checks ran.
"""
from contextlib import ExitStack
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import time

from wayland import CONFIG, DOCS, OPENED, RUNTIME, daemon, process, wait_for


def wait_long(probe, seconds=30):
    """`wait_for` for slow first starts: a nested compositor may take seconds to draw."""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if value := probe():
            return value
        time.sleep(.1)
    raise AssertionError(f"Timed out after {seconds} s waiting for {probe!r}")


def sockets():
    return {p.name for p in RUNTIME.glob("wayland-*") if p.is_socket()}


def new_socket(before):
    return wait_for(lambda: next(iter(sockets() - before), None))


def start(name, stack):
    """Start the compositor; return the WAYLAND_DISPLAY clients use."""
    os.environ.update(XDG_SESSION_TYPE="wayland", WLR_LIBINPUT_NO_DEVICES="1")
    if name == "mutter":
        os.environ["XDG_CURRENT_DESKTOP"] = "GNOME"
        before = sockets()
        stack.enter_context(process("mutter", "--headless", "--wayland", "--no-x11",
                                    "--virtual-monitor", "1280x800"))
        return new_socket(before)
    if name == "hyprland":
        before = sockets()
        stack.enter_context(process("kwin_wayland", "--virtual", "--width", "1600", "--height", "1000",
                                    "--no-lockscreen", "--socket", "kwin-host"))
        wait_long(lambda: (RUNTIME / "kwin-host").is_socket())
        os.environ["WAYLAND_DISPLAY"] = "kwin-host"
        os.environ["XDG_CURRENT_DESKTOP"] = "Hyprland"
        Path("hyprland.conf").write_text("monitor=,1280x800,auto,1\nmisc {\n disable_hyprland_logo = true\n}\n")
        before = sockets()
        stack.enter_context(process("Hyprland", "-c", str(Path("hyprland.conf").absolute())))
        return wait_long(lambda: next((s for s in sockets() - before if s != "kwin-host"), None))
    os.environ.update(WLR_BACKENDS="headless", WLR_RENDERER="pixman", WLR_HEADLESS_OUTPUTS="1")
    Path("sway.conf").write_text("output * mode 1600x1000\nxwayland disable\ndefault_border none\n")
    before = sockets()
    stack.enter_context(process("sway", "-c", str(Path("sway.conf").absolute())))
    host = new_socket(before)
    if name == "sway":
        os.environ["XDG_CURRENT_DESKTOP"] = "sway"
        return host
    os.environ["WAYLAND_DISPLAY"] = host
    before = sockets()
    if name == "cosmic":
        os.environ["XDG_CURRENT_DESKTOP"] = "COSMIC"
        stack.enter_context(process("cosmic-comp"))
    else:
        raise SystemExit(f"unknown compositor {name}")
    nested = new_socket(before)
    # Nested clients must not reach the host Sway.
    for key in ("SWAYSOCK", "WLR_BACKENDS", "WLR_RENDERER", "WLR_HEADLESS_OUTPUTS"):
        os.environ.pop(key, None)
    return nested


KEYSYMS = {"Down": 0xFF54, "Return": 0xFF0D}


class RemoteDesktop:
    """Keys typed into Mutter through org.gnome.Mutter.RemoteDesktop."""

    def __init__(self):
        from gi.repository import Gio, GLib
        self.glib = GLib
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        name = "org.gnome.Mutter.RemoteDesktop"
        created = self.bus.call_sync(name, "/org/gnome/Mutter/RemoteDesktop", name, "CreateSession",
                                     None, None, Gio.DBusCallFlags.NONE, 5000, None)
        self.path = created.unpack()[0]
        self.call("Start", None)

    def call(self, method, args):
        name = "org.gnome.Mutter.RemoteDesktop"
        self.bus.call_sync(name, self.path, name + ".Session", method, args, None, 0, 5000, None)

    def key(self, keysym):
        for pressed in (True, False):
            self.call("NotifyKeyboardKeysym", self.glib.Variant("(ub)", (keysym, pressed)))
            time.sleep(0.02)

    def type(self, *steps):
        for step in steps:
            if step in KEYSYMS:
                self.key(KEYSYMS[step])
            else:
                for char in step:
                    self.key(ord(char))
            time.sleep(0.6)


def keyboard(name):
    """A function that types its steps into the compositor, or None."""
    if name == "mutter":
        try:
            remote = RemoteDesktop()
        except Exception as error:  # noqa: BLE001 - reported as a skipped check
            print(f"SKIP mutter: remote desktop unavailable ({error})")
            return None
        return remote.type
    if subprocess.run(["wtype", "-k", "Shift_L"], capture_output=True, timeout=5).returncode != 0:
        return None

    def wtype(*steps):
        args = []
        for step in steps:
            args += ["-k", step] if step in KEYSYMS else [step]
            args += ["-s", "600"]
        subprocess.run(["wtype", *args], check=True, timeout=15)
    return wtype


def drawn(trace):
    """Whether the app's Wayland trace shows a configured window that committed a buffer."""
    text = trace.read_text(errors="replace") if trace.exists() else ""
    return "xdg_toplevel" in text and "ack_configure" in text and "wl_surface" in text and ".attach(" in text


def main(name):
    assert Path.home() == Path.cwd() / "home" and CONFIG.exists()
    OPENED.unlink(missing_ok=True)
    with ExitStack() as stack:
        os.environ["WAYLAND_DISPLAY"] = start(name, stack)
        time.sleep(1)
        typing = keyboard(name)
        model = stack.enter_context(socket.socket())
        model.bind(("127.0.0.1", 0))
        model.listen()
        model.setblocking(False)
        settings = json.loads(CONFIG.read_text())
        settings.update(active_model="test", models={"test": {
            "provider": "openai_compatible", "model": "never-call",
            "base_url": f"http://127.0.0.1:{model.getsockname()[1]}/v1"}})
        trace = Path("app-wayland.log").absolute()
        with daemon(json.dumps(settings)):
            with open(trace, "w") as log:
                app = subprocess.Popen(["happy-bot", "app"], stderr=log,
                                       env={**os.environ, "WAYLAND_DEBUG": "client"})
            try:
                wait_long(lambda: drawn(trace) or app.poll() is not None)
                time.sleep(1)
                assert app.poll() is None, f"the app exited with {app.returncode}"
                assert drawn(trace), "the window was never configured and drawn"
                print(f"PASS {name}: the search window launched, configured and drew")
                if typing:
                    typing("tax return", "Down", "Return")
                    wait_long(OPENED.is_file)
                    assert OPENED.read_text().splitlines() == [DOCS[1]], OPENED.read_text()
                    print(f"PASS {name}: typed search, Down and Enter opened the second match")
                else:
                    print(f"SKIP {name}: no way to type keys, keyboard search not driven")
            finally:
                app.terminate()
                app.wait(timeout=5)
        try:
            model.accept()
        except BlockingIOError:
            print(f"PASS {name}: zero connections to the configured model")
        else:
            raise AssertionError("Contacted the model during instant search")


if __name__ == "__main__":
    main(sys.argv[1])
