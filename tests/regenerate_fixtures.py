#!/usr/bin/env python3
"""Rebuild or verify clean-commit Python response fixtures from synthetic config inputs.

Run with the reference repo path and optionally --check. A temporary detached worktree
and private fake desktop supply the Python handlers. SHA verification precedes imports.
The later working-tree wire contracts remain frozen in crates/daemon/tests/fixtures.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace

HERE = Path(__file__).resolve().parent
FIXTURES = HERE.parent / "crates/daemon/tests/fixtures"
MANIFEST = HERE / "reference/source.json"
OUTPUT = HERE / "reference/python.json"


def render(checkout, sandbox):
    os.chdir(sandbox)
    os.environ.clear()
    os.environ.update(HOME="/happy-bot-fixture/home", PATH="bin", LOGNAME="test-user",
                      XDG_CONFIG_HOME=str(sandbox / "config"), XDG_DATA_HOME=str(sandbox / "data"),
                      XDG_RUNTIME_DIR=str(sandbox / "runtime"), TZ="UTC")
    for folder in ("config/happy-bot", "data/happy-bot", "runtime", "bin"):
        Path(folder).mkdir(parents=True)
    for terminal in ("konsole", "kwi", "xterm"):
        binary = Path("bin") / terminal
        binary.touch(mode=0o700)
    Path("config/user-dirs.dirs").write_text('XDG_DOWNLOAD_DIR="$HOME/Incoming"\n')
    sys.path.insert(0, str(checkout / "src"))
    from happy_bot import daemon_routes, settings, spend
    from happy_bot.daemon_http import DaemonState
    import time

    Path("data/happy-bot/spend.json").write_text(json.dumps(
        {time.strftime("%Y-%m"): {"local": {"cost": 1.0}}}))
    cases = {}
    for name in ("missing", "legacy", "current", "custom", "invalid"):
        raw = json.loads((FIXTURES / (name + ".json")).read_text())["config"]
        if name == "current":
            # This revision predates these Stage 1 extensions.
            del raw["skynet_mode"]
            raw["models"]["remote"]["provider"] = "openai_responses"
        path = Path("config/happy-bot/config.json")
        path.unlink(missing_ok=True)
        if raw is not None:
            path.write_text(json.dumps(raw))
        error = ""
        try:
            value = settings.load_settings(path)
        except settings.SettingsError as exc:
            value, error = settings.default_settings(), str(exc)
        state = DaemonState("127.0.0.1", 12345, Path("runtime"))
        server = SimpleNamespace(settings=value, settings_error=error, state=state,
                                 voice=SimpleNamespace(active=False))
        health = daemon_routes.health(server, {}, {})[1]
        for dynamic in ("uid", "pid", "base_url"):
            health[dynamic] = "$" + dynamic
        cases[name] = dict(config=raw, health=health, settings=daemon_routes.get_settings(server, {}, {})[1])
    # These pre-existing semantic errors must remain reproducible on the pinned revision.
    for row in json.loads((FIXTURES / "invalid_fields.json").read_text()):
        try:
            settings.validate_settings(row["config"])
        except settings.SettingsError as exc:
            if str(exc) != row["message"]:
                raise AssertionError(f"Python field diagnostic changed for {row['config']}")
        else:
            raise AssertionError(f"Python accepted invalid input {row['config']}")
    return json.dumps(cases, indent=2, ensure_ascii=False, sort_keys=True) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repository", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    git = ["git", "-C", str(args.repository.resolve())]
    manifest = json.loads(MANIFEST.read_text())
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp) / "kde"
        subprocess.run([*git, "worktree", "add", "--quiet", "--detach", tree, manifest["commit"]], check=True)
        try:
            for path, digest in manifest["sha256"].items():
                if hashlib.sha256((tree / path).read_bytes()).hexdigest() != digest:
                    sys.exit(f"Python reference SHA-256 mismatch for {path}")
            env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
            code = "import runpy,sys,pathlib; m=runpy.run_path(sys.argv[1]); print(m['render'](pathlib.Path(sys.argv[2]),pathlib.Path(sys.argv[3])),end='')"
            result = subprocess.check_output([sys.executable, "-I", "-B", "-c", code, __file__, tree, tmp], env=env)
        finally:
            subprocess.run([*git, "worktree", "remove", "--force", tree], check=True)
    if args.check:
        if result != OUTPUT.read_bytes():
            sys.exit("Python response fixtures differ from pinned reference")
    else:
        OUTPUT.write_bytes(result)


if __name__ == "__main__":
    main()
