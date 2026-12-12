"""Exercise real discovery with synthetic homes. Run only via tests/session.sh."""
import json
import os
from pathlib import Path
import socket
import subprocess
import time


def status(*args, ok=True):
    result = subprocess.run(["happy-bot", *args, "status"], capture_output=True, text=True, timeout=7)
    assert (result.returncode == 0) == ok, result.stderr
    assert "7543526789" not in result.stderr + result.stdout
    return json.loads(result.stdout) if result.stdout else {}


def stop(child):
    if child.poll() is None:
        child.terminate()
        child.wait(timeout=3)
        assert child.returncode == 0


def start(*args):
    return subprocess.Popen(["happy-bot-daemon", "--foreground", *args], stderr=subprocess.DEVNULL)


def wait_ready(root, children):
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        if (root / "daemon.json").exists() and sum(p.poll() is None for p in children) == 1:
            return next(p for p in children if p.poll() is None)
        time.sleep(.01)
    raise AssertionError("expected exactly one session")


def exercise():
    assert not Path("/proc").exists() and Path.cwd() == Path("/work")
    home = Path.home()
    config = home / ".config/happy-bot/config.json"
    config.parent.mkdir(parents=True)
    config.write_text('{"history_days":0,"ui":{"robot_style":"rivet"}}')
    relative = Path("relative/happy-bot/config.json")
    relative.parent.mkdir(parents=True)
    relative.write_text('{"history_days":22}')
    os.environ.update(XDG_CONFIG_HOME="relative", XDG_RUNTIME_DIR="relative",
                      XDG_DATA_HOME="relative", XDG_CACHE_HOME="relative")
    root = Path("/tmp") / f"happy-bot-{os.getuid()}"
    with socket.socket() as busy:
        busy.bind(("127.0.0.1", 19000))
        busy.listen()
        explicit = start("--port", "19000")
        assert explicit.wait(timeout=3) != 0
        children = [start() for _ in range(4)]
        try:
            child = wait_ready(root, children)
            reply = status()
            assert reply["pid"] == child.pid and reply["uid"] == os.getuid()
            assert reply["settings_source"] == "file" and reply["status"] == "idle"
            assert reply["ui"]["robot_style"] == "rivet"
            assert not reply["base_url"].endswith(":19000")
            assert status("--url", reply["base_url"]) == reply
            status("--url", "http://127.0.0.1:19000", ok=False)
            assert not relative.with_name("daemon.json").exists()
            for path, mode in ((root, 0o700), (root / "token", 0o600), (root / "daemon.json", 0o600)):
                path.chmod(mode | 0o044)
                status(ok=False)
                path.chmod(mode)
            state = root / "daemon.json"
            original = state.read_bytes()
            for key, value in (("uid", 1), ("schema", "?"), ("pid", -1), ("base_url", "https://example.invalid")):
                state.write_text(json.dumps({**json.loads(original), key: value}))
                status(ok=False)
            state.write_bytes(original)
            token = root / "token"
            copy = root / "saved"
            token.rename(copy)
            token.symlink_to(copy)
            status(ok=False)
            token.unlink()
            copy.rename(token)
            assert status() == reply
        finally:
            for child in children:
                stop(child)
        assert not (root / "token").exists()
        # The default port is free below. Force a random one and a custom runtime.
    os.environ["XDG_RUNTIME_DIR"] = "/tmp/new-runtime"
    config.write_text('{"home":{"token":7543526789}}')
    child = start("--port", "0")
    try:
        wait_ready(Path("/tmp/new-runtime/happy-bot"), [child])
        reply = status(ok=False)
        assert reply["status"] == "recovery" and "token" in reply["settings_error"]
    finally:
        stop(child)
    print(f"UID {os.getuid()} passed startup race, discovery, privacy and recovery")


if __name__ == "__main__":
    exercise()
