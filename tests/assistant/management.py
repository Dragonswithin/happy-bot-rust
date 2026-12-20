"""CLI setup, redacted backup, validation, private permissions and non-overwrite."""
import copy
import json
from pathlib import Path
import stat
import subprocess
import time

assert Path.home() == Path.cwd() / "home"
key = "private-key-for-fixture"
header = "private-header-for-fixture"


def run(*args, input_text="", fails=False):
    result = subprocess.run(["happy-bot", *args], capture_output=True, text=True,
                            input=input_text, timeout=30)
    assert key not in result.stdout + result.stderr and header not in result.stdout + result.stderr
    assert (result.returncode != 0) == fails, (args[0], result.stderr[:180])
    return result.stdout


def cli(*args, **kwargs):
    data = json.loads(run(*args, **kwargs))
    assert data.get("ok") is not False, data.get("error")
    return data


settings = cli("settings")["settings"]
url = settings["models"]["Demo"]["base_url"]
assert run("endpoint").strip().startswith("http://127.0.0.1:")
assert cli("model", "probe", url)["models"][0]["id"] == "demo"
partial = subprocess.run(["happy-bot", "ask", "--ephemeral", "Partial reply fixture"],
                         capture_output=True, text=True, timeout=10)
assert partial.returncode and partial.stdout.strip() == "Only the first half", partial
assert "output limit" in partial.stderr, partial.stderr
events = run("ask", "--json", "--ephemeral", "Partial reply fixture", fails=True)
assert json.loads(events.splitlines()[-1])["stop"] == "length"
cli("model", "add", "Extra", "--url", url, "--header", "x-fixture=" + header,
    "--key-stdin", "--vision", input_text=key + "\n")
added = cli("model", "list")
assert added["configured_order"][0] == "Extra", added
assert added["active_model"] == cli("settings")["ranked_models"][0], added
assert cli("model", "test", "Extra")["answers"]
assert cli("model", "check", "Demo")["models"][0]["name"] == "Demo"
cli("model", "use", "Demo")
cli("policy", "everything")
assert cli("policy")["approval_policy"] == "everything"
folder = str(Path.home() / "Media")
cli("folders", "Videos", folder)
assert cli("folders")["folders"]["Videos"] == folder
cli("folders", "Videos", "default")
report = run("doctor", fails=True)
assert "AI model" in report and "File search" in report and "Typing into other apps" in report


def save(profile):
    return cli("ui-request", input_text=json.dumps(dict(
        operation="request", method="PUT", path="/settings", body={"settings": profile})))


# Compare the CLI's effective default with an actual unqualified turn.
profile = cli("settings")["settings"]
original_auto = profile["auto_rank_models"]
profile["active_model"] = "Demo"
profile["model_order"] = ["Demo", "Extra"]
profile["models"]["Extra"]["chat_router"] = True
for auto, first in ((True, "Extra"), (False, "Demo")):
    profile["auto_rank_models"] = auto
    profile = save(profile)["settings"]
    listing = cli("model", "list")
    assert listing["configured_order"] == ["Demo", "Extra"], listing
    events = run("ask", "--json", "--ephemeral", "Tell me the report number.").splitlines()
    assert listing["active_model"] == listing["model_order"][0] == json.loads(events[0])["model"] == first
profile["auto_rank_models"] = original_auto
profile["models"]["Extra"]["chat_router"] = False
save(profile)


# Rehearse an unavailable service manager in this private session. Doctor
# must distinguish missing unit files from the saved routine definition.
manager = Path("bin/systemctl")
assert not manager.exists()
manager.write_text('#!/bin/sh\necho "fixture manager failed" >&2\nexit 1\n')
manager.chmod(0o700)
profile = cli("settings")["settings"]
profile["routines"]["Doctor"] = dict(request="Fixture", schedule="daily")
assert "fixture manager failed" in save(profile)["warning"]
for file in Path("config/systemd/user").glob("happy-bot-routine-doctor-*"):
    file.unlink()
broken = run("doctor", fails=True)
assert "FAIL Routines" in broken and "is missing" in broken, broken
assert "FAIL Background service" in broken and "fixture manager failed" in broken, broken
manager.write_text("#!/bin/sh\nexit 0\n")
saved = save(cli("settings")["settings"])
assert not saved.get("warning")
recovered = run("doctor", fails=True)
assert "ok   Routines" in recovered and "ok   Background service" in recovered, recovered
del saved["settings"]["routines"]["Doctor"]
save(saved["settings"])
manager.unlink()

run("ask", "--model", "Demo", "A private backup test")
row = cli("history")["conversations"][0]
assert cli("history", row["id"])
backup = Path("backup.json")
summary = cli("export", str(backup))
assert stat.S_IMODE(backup.stat().st_mode) == 0o600 and summary["conversations"] > 0
assert key not in backup.read_text() and header not in backup.read_text()
run("export", str(backup), fails=True)
doc = json.loads(backup.read_text())
assert doc["format"] == "happy-bot-export" and doc["version"] == 1
doc["conversations"][0]["title"] = "Should never replace existing records"
item = copy.deepcopy(doc["conversations"][0])
item.update(id="testImport", updated=time.time(), title="A second chat")
doc["conversations"].append(item)
copyfile = Path("second.json")
copyfile.write_text(json.dumps(doc))
assert cli("import", str(copyfile))["conversations_added"] == 1
assert cli("import", str(copyfile))["conversations_added"] == 0
assert "Should never replace" not in run("history")
assert "A second chat" in run("history")
assert stat.S_IMODE(Path("data/happy-bot/conversations/testImport.json").stat().st_mode) == 0o600
stored = json.loads(Path("config/happy-bot/config.json").read_text())
assert stored["models"]["Extra"]["api_key"] == key
assert stored["models"]["Extra"]["headers"]["x-fixture"] == header
doc["settings"]["approval_policy"] = "danger"
item.update(id="../escape")
copyfile.write_text(json.dumps(doc))
run("import", str(copyfile), fails=True)
assert cli("policy")["approval_policy"] == "everything"
assert not Path("data/happy-bot/escape.json").exists()
item.update(id="doNotKeep")
doc["settings"]["approval_policy"] = "invalid"
copyfile.write_text(json.dumps(doc))
run("import", str(copyfile), fails=True)
assert not Path("data/happy-bot/conversations/doNotKeep.json").exists()
cli("model", "remove", "Extra")
cli("policy", settings["approval_policy"])
assert "Extra" not in cli("model", "list")["models"]
print("PASS CLI management, diagnostics, private backup, validation, rollback and preserved keys")
