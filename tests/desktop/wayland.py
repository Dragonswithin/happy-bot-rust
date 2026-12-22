"""Exercise the installed entry point without connecting to the user's compositor."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import socket
import subprocess
import time

RUNTIME = Path(os.environ["XDG_RUNTIME_DIR"])
CONFIG = Path("config/happy-bot/config.json")
OPENED = Path.home() / "opened"
DOCS = Path("paths").read_text().splitlines()
APP_ID = "io.github.dragonswithin.happybot.rust"


def wait_for(probe, tries=120):
    for _ in range(tries):
        if value := probe():
            return value
        time.sleep(.05)
    raise AssertionError(f"Timed out waiting for {probe!r}")


@contextmanager
def process(*args):
    child = subprocess.Popen(args)
    try:
        yield child
        assert child.poll() is None, (args, child.returncode)
    finally:
        child.terminate()
        try:
            child.wait(timeout=4)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait()
            raise


@contextmanager
def daemon(data, recovery=False):
    CONFIG.write_text(data)
    with process("happy-bot-daemon", "--foreground", "--port", "0") as child:
        record = RUNTIME / "happy-bot/daemon.json"
        wait_for(lambda: record.is_file() and json.loads(record.read_bytes())["pid"] == child.pid)
        result = subprocess.run(["happy-bot", "status"], text=True, capture_output=True, timeout=6)
        assert result.returncode == int(recovery)
        expected = "recovery" if recovery else "idle"
        assert json.loads(result.stdout)["status"] == expected
        yield
    assert CONFIG.read_text() == data


def type_keys(*keys):
    # Give the compositor time to attach wtype's temporary keyboard before typing.
    subprocess.run(["wtype", "-k", "Shift_L", "-s", "90", "-d", "14", *keys],
                   check=True, timeout=5)


def window():
    state = subprocess.check_output(["swaymsg", "-r", "-t", "get_tree"], timeout=3)
    return f'"{APP_ID}"' in state.decode()


def check_icon():
    # KWin supplies the desktop theme. This Sway session deliberately has
    # none, so a missing fallback leaves an empty rounded close button.
    def find(node):
        if node.get("app_id") == APP_ID:
            return node
        for child in node["nodes"] + node["floating_nodes"]:
            if result := find(child):
                return result

    node = find(json.loads(subprocess.check_output(["swaymsg", "-r", "-t", "get_tree"], timeout=3)))
    assert node and node["rect"]["width"] < 1250, "Window should float at its requested size"
    rect, surface = node["rect"], node["window_rect"]
    x = rect["x"] + surface["x"] + surface["width"] - 32
    y = rect["y"] + surface["y"] + 32
    picture = subprocess.check_output(
        ["grim", "-g", f"{x - 10},{y - 10} 20x20", "-t", "ppm", "-"], timeout=4)
    pixels = picture.split(b"\n", 3)[-1]
    brightness = [sum(pixels[i:i + 3]) // 3 for i in range(0, len(pixels), 3)]
    assert max(brightness) - min(brightness) > 84, "Missing or indistinct close icon"
    print("PASS visible close icon without a configured desktop theme")


def verify_search(config):
    with daemon(config):
        # The first start reads Qt from disk and compiles the QML. That took over 6 s on a busy computer.
        wait_for(window, tries=600)
        time.sleep(.4)
        check_icon()
        type_keys("tax return", "-s", "500", "-k", "Down", "-k", "Return")
        wait_for(OPENED.is_file)
        assert OPENED.read_text().splitlines() == [DOCS[1]]
        type_keys("nomatchxyz", "-k", "Return", "-s", "400", "-k", "Escape")
        type_keys("tax return")
        time.sleep(.6)
        Path(DOCS[0]).unlink()
        type_keys("-k", "Return")
        time.sleep(.4)
        assert OPENED.read_text().splitlines() == [DOCS[1]]
        Path(DOCS[0]).touch()
        type_keys("-k", "Escape")
    print("PASS native Wayland app identity, keyboard selection, miss and deleted result")

    with daemon('{"agent":{"local_only":"invalid"}}', recovery=True):
        type_keys("-M", "ctrl", "l", "-m", "ctrl")
        time.sleep(.5)
        type_keys("tax return", "-k", "Return")
        time.sleep(.4)
        assert OPENED.read_text().splitlines() == [DOCS[1]]
    with daemon(config):
        type_keys("-k", "Escape", "-M", "ctrl", "l", "-m", "ctrl")
        time.sleep(.5)
        type_keys("tax return", "-k", "Return")
        wait_for(lambda: OPENED.read_text().splitlines() == [DOCS[1], DOCS[0]])
        assert window()
    print("PASS same window through recovery and two daemon restarts")


def main():
    assert Path.home() == Path.cwd() / "home" and CONFIG.exists()
    assert not any(os.getenv(k) for k in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "SWAYSOCK", "DISPLAY"))
    assert not list(RUNTIME.glob("wayland-*"))
    OPENED.unlink()
    os.environ.update(WLR_BACKENDS="headless", WLR_RENDERER="pixman", WLR_HEADLESS_OUTPUTS="1",
                      WLR_LIBINPUT_NO_DEVICES="1", XDG_CURRENT_DESKTOP="sway", XDG_SESSION_TYPE="wayland")
    Path("sway.conf").write_text("output * mode 1280x800\nxwayland disable\ndefault_border none\n")
    with process("sway", "-c", str(Path("sway.conf").absolute())), socket.socket() as model:
        os.environ["WAYLAND_DISPLAY"] = wait_for(
            lambda: next((p.name for p in RUNTIME.glob("wayland-*") if p.is_socket()), None))
        os.environ["SWAYSOCK"] = str(wait_for(lambda: next(RUNTIME.glob("sway-ipc*.sock"), None)))
        model.bind(("127.0.0.1", 0))
        model.listen()
        model.setblocking(False)
        settings = json.loads(CONFIG.read_text())
        settings.update(active_model="test", models={"test": {
            "provider": "openai_compatible", "model": "never-call",
            "base_url": f"http://127.0.0.1:{model.getsockname()[1]}/v1"}})
        with process("happy-bot", "app"):
            verify_search(json.dumps(settings))
        try:
            model.accept()
        except BlockingIOError:
            print("PASS zero connections to the configured model")
        else:
            raise AssertionError("Contacted the model during instant search")


if __name__ == "__main__":
    main()
