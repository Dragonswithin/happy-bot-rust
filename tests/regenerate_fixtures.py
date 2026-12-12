#!/usr/bin/env python3
"""Rebuild or verify clean-commit Python response fixtures from synthetic config inputs.

Run with the reference repo path and optionally --check. A temporary detached worktree
and private fake desktop supply the Python handlers. SHA verification precedes imports.
Run both releases in separate interpreters so Python imports cannot cross revisions.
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
REFERENCE = HERE / "reference"


def inputs(current, suggested):
    for name in ("missing", "legacy", "current", "custom", "invalid"):
        raw = json.loads((FIXTURES / (name + ".json")).read_text())["config"]
        if name == "current" and not current:
            # The first release predates these Stage 1 extensions.
            del raw["skynet_mode"]
            raw["models"]["remote"]["provider"] = "openai_responses"
        yield name, raw
    if not current:
        return
    for limit in (10_000, 5_000_000, 10_000_000, 20_000_000, 50_000_000):
        yield f"document-{limit}", {
            "semantic_search": {"max_chars": limit}, "agent": {"local_only": True},
            "history_days": 0, "approval_policy": "everything",
        }
    model = dict(provider="openai_compatible", model=" demo ", base_url="https://example.invalid/v1/",
                 api_key="synthetic-secret", headers={"Demo": "synthetic-secret"})
    yield "migration", {
        "models": {
            "stale": dict(model, routing_profile={"identity": ["old"], "reply_ms": "old"}),
            "extra": dict(model, routing_profile={"other": "test"}),
            "current": dict(model, routing_profile={
                "identity": [model["provider"], model["base_url"].rstrip("/"), "demo"],
                "reply_ms": 150, "other": "old"}),
        },
        "model_order": ["stale", "extra", "current"],
        "agent": {"instructions": suggested + "\n- demo\n- demo", "local_only": True},
        "pim": {"dav": None, "mail": None},
        "ui": {"web_pins": ["https://faß.de/a", "http://www.fass.de/b", "https://例子.测试/"]},
        "storage": {"models": "~//Shelf", "archives": "~/Fotos/../Café"},
        "history_days": 0,
    }



def render(checkout, sandbox, current):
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
    suggested = settings.default_settings()["agent"]["instructions"]
    for name, raw in inputs(current, suggested):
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
    if current:
        for number, raw in enumerate(json.loads((REFERENCE / "rejected.json").read_text())):
            try:
                settings.validate_settings(raw)
            except settings.SettingsError:
                continue
            raise AssertionError(f"KDE accepted rejected case {number}")
    return json.dumps(cases, indent=2, ensure_ascii=False, sort_keys=True) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repository", type=Path)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    if sys.version_info < (3, 12):
        parser.error("the pinned KDE modules require Python 3.12 or newer to regenerate fixtures")
    git = ["git", "-C", str(args.repository.resolve())]
    for label in ("source", "kde"):
        verify(git, label, args.check)


def verify(git, label, check):
    manifest = json.loads((REFERENCE / f"{label}.json").read_text())
    output = REFERENCE / ("python.json" if label == "source" else "python-kde.json")
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp) / "kde"
        subprocess.run([*git, "worktree", "add", "--quiet", "--detach", tree, manifest["commit"]], check=True)
        try:
            for path, digest in manifest.get("git_objects", {}).items():
                ref = f"{manifest['commit']}:{path}"
                if subprocess.check_output([*git, "rev-parse", ref], text=True).strip() != digest:
                    sys.exit(f"KDE reference object mismatch for {path}")
            for path, digest in manifest.get("sha256", {}).items():
                if hashlib.sha256((tree / path).read_bytes()).hexdigest() != digest:
                    sys.exit(f"Python reference SHA-256 mismatch for {path}")
            env = dict(os.environ, PYTHONDONTWRITEBYTECODE="1")
            code = "import runpy,sys,pathlib; m=runpy.run_path(sys.argv[1]); print(m['render'](pathlib.Path(sys.argv[2]),pathlib.Path(sys.argv[3]),sys.argv[4]=='kde'),end='')"
            result = subprocess.check_output([sys.executable, "-I", "-B", "-c", code, __file__, tree, tmp, label], env=env)
        finally:
            subprocess.run([*git, "worktree", "remove", "--force", tree], check=True)
    if check:
        if result != output.read_bytes():
            sys.exit(f"Response fixtures differ from {label} reference")
    else:
        output.write_bytes(result)


if __name__ == "__main__":
    main()
