"""Runs only under system.sh, with synthetic hwmon and a disposable child process."""
import json
import os
from pathlib import Path
import signal
import subprocess as sp
import time

assert Path.home() == Path("/tmp/home") and os.environ.get("WAYLAND_DISPLAY") == "wayland-fixture"
runtime = Path("/tmp/runtime/happy-bot")
for directory in [Path.home(), runtime.parent, Path("/tmp/bin")]:
    directory.mkdir(mode=0o700)
chip = Path("/sys/class/hwmon/hwmon1")
chip.mkdir(parents=True)
(chip / "name").write_text("k10temp")
(chip / "temp1_label").write_text("Tctl")
(chip / "temp1_input").write_text("99000")
(chip / "temp2_label").write_text("Tdie")
(chip / "temp2_input").write_text("70000")
send = Path("/tmp/bin/notify-send")
send.write_text('#!/usr/bin/python3\nimport sys\nwith open("/tmp/sent", "a") as log: print(*sys.argv[1:], file=log)\n')
send.chmod(0o700)
sent = Path("/tmp/sent")


def call(path, **body):
    req = dict(operation="request", path=path, method="POST" if body else "GET", body=body)
    child = sp.run(["happy-bot", "ui-request"], text=True, input=json.dumps(req),
                   timeout=6, capture_output=True, check=True)
    return json.loads(child.stdout)


def wait(predicate, timeout=6):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        if predicate():
            return
        time.sleep(.05)
    raise AssertionError("Timed out waiting for fixture state")


service = sp.Popen(["happy-bot-daemon", "--foreground", "--port", "0"])
target = sp.Popen(["sleep", "40"])
try:
    wait(lambda: (runtime / "daemon.json").exists())
    before = call("/system/overview")
    assert before["ok"] and len(before["health"]["sensors"]) == 2, before
    assert before["cpu"]["temp_c"] == 70 and before["cpu"]["high_c"] is None
    assert all(row["alarm"] == "" for row in before["health"]["sensors"])
    assert not sent.exists()
    (chip / "temp2_max").write_text("80000")
    (chip / "temp2_input").write_text("84000")
    wait(sent.exists)
    assert "Temperature alert" in sent.read_text()
    now = call("/system/overview")
    assert now["cpu"]["temp_c"] == 84 and now["cpu"]["high_c"] == 80
    changed = now["health"]["sensors"][1]
    assert changed["alarm"] == "High temperature"
    assert call("/ui", changes={"sensor_rules": {changed["id"]: {"mode": "ignore"}}})["ok"]
    wait(lambda: call("/system/overview")["health"]["sensors"][1]["mode"] == "ignore")
    assert len(sent.read_text().splitlines()) == 1
    assert len(call("/system/overview")["history"]["temp"]) >= 2

    # Saving one row must leave all the other rows alone. Include a SMART
    # setting and a fractional calibration alongside the temperature rules.
    die = changed["id"]
    control = before["health"]["sensors"][0]["id"]
    custom = {"mode": "custom", "note": "Cooling control", "offset": -0.5, "high": 110.0}
    smart = {"enabled": False, "error_step": 3}
    rules = {control: custom, "smart:test": smart}
    edited = call("/ui", changes={"sensor_rules": rules})
    assert edited["ui"]["sensor_rules"] == {**rules, die: {"mode": "ignore"}}
    # An old window cannot reset a newly edited sensor.
    stale = call("/ui", changes={"sensor_rules": {control: None}}, expected_sensor_rules={control: None})
    assert not stale["ok"] and stale["code"] == "stale", stale
    # JavaScript serializes 110.0 as 110.
    reset = call("/ui", changes={"sensor_rules": {control: None}},
                 expected_sensor_rules={control: {**custom, "high": 110}})
    assert reset["ui"]["sensor_rules"] == {die: {"mode": "ignore"}, "smart:test": smart}
    (chip / "temp2_input").write_text("71000")
    assert call("/ui", changes={"sensor_rules": {die: None}})["ui"]["sensor_rules"] == {"smart:test": smart}
    wait(lambda: call("/system/overview")["health"]["sensors"][1]["mode"] == "recommended")
    assert call("/system/overview")["health"]["sensors"][1]["high"] == 80

    # A device range on a fan is informational until a custom alarm is enabled.
    (chip / "fan1_input").write_text("1600")
    (chip / "fan1_max").write_text("1200")
    wait(lambda: len(call("/system/overview")["health"]["sensors"]) == 3)
    fan = call("/system/overview")["health"]["sensors"][0]
    assert fan["unit"] == "RPM" and fan["alarm"] == ""
    enabled = {"mode": "custom", "low": 400, "critical": 1500}
    assert call("/ui", changes={"sensor_rules": {fan["id"]: enabled}})["ok"]
    wait(lambda: "Critical reading" in sent.read_text())
    assert call("/ui", changes={"sensor_rules": {fan["id"]: {"mode": "custom", "low": 400}}})["ok"]
    wait(lambda: call("/system/overview")["health"]["sensors"][0]["alarm"] == "")
    assert call("/ui", changes={"sensor_rules": {fan["id"]: None}})["ui"]["sensor_rules"] == {"smart:test": smart}
    assert not call("/system/smart-access", drives=["/dev/sda"], enable=True)["ok"]
    programs = call("/system/programs?sort=user&order=asc")["programs"]
    selected = next(p for p in programs if p["pid"] == target.pid)
    assert selected["name"] == "sleep" and selected["mine"] and not selected["protected"]
    assert not call("/system/stop", pid=service.pid)["ok"]
    assert not call("/system/stop", pid=target.pid, started=selected["started"] + 1)["ok"]
    assert target.poll() is None
    assert call("/system/stop", pid=target.pid, started=selected["started"])["ok"]
    assert target.wait(timeout=2) == -signal.SIGTERM
    assert "stop_program" in (runtime / "actions.jsonl").read_text()
    print("PASS sensor sampling, alerts, live ignore, process identity, protected daemon and audited quit")
finally:
    for child in [service, target]:
        if child.poll() is None:
            child.terminate()
        child.wait(timeout=4)
