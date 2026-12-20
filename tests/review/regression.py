"""Regression tests for the December 2026 review of f879c3d.

Run with Python 3.11 or newer and a Linux happy-bot-daemon binary.
Linux only. Uses bubblewrap, isolated networking and disposable HOME and XDG
directories. No account or running service is needed. H01 reads scripts/uninstall.sh
from the checkout and invokes it only in the isolated empty test environment.
H10 writes only a draft to a simulated mailbox.
Run from anywhere, supplying the path to an already built executable.

    python3 -IB tests/review/regression.py PATH_TO_DAEMON [H02 H03 ...]

The runner distinguishes observed failures from test setup problems.
Exit status 0 means these checks passed, 1 means a regression was observed,
and 2 means at least one check was inconclusive or setup failed.
"""

from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import datetime
import hashlib
import json
import os
import re
import shutil
import socketserver
from email.parser import BytesParser
from email.utils import parseaddr
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request


WORK = Path("/work")
DAEMON = Path("/test/happy-bot-daemon")


def isolated(binary, cases):
    bwrap = shutil.which("bwrap")
    if not bwrap or not binary.is_file() or not os.access(binary, os.X_OK):
        print("Need bubblewrap and a path to an executable Linux daemon.", file=sys.stderr)
        return 2
    with tempfile.TemporaryDirectory(prefix="happy-review.", dir="/var/tmp") as work:
        mounts = []
        if "H01" in cases:
            script = Path(__file__).resolve().parents[2] / "scripts/uninstall.sh"
            mounts = ["--ro-bind", str(script), "/test/uninstall.sh"]
        cmd = [
            bwrap, "--die-with-parent", "--new-session", "--unshare-all",
            "--uid", "12001", "--gid", "12001",
            "--ro-bind", "/usr", "/usr", "--ro-bind", "/bin", "/bin",
            "--ro-bind-try", "/lib", "/lib", "--ro-bind-try", "/lib64", "/lib64",
            "--dir", "/etc", "--ro-bind-try", "/etc/ld.so.cache", "/etc/ld.so.cache",
            "--ro-bind-try", "/etc/passwd", "/etc/passwd",
            "--ro-bind-try", "/etc/ssl/certs", "/etc/ssl/certs",
            "--ro-bind-try", "/etc/ca-certificates/extracted", "/etc/ca-certificates/extracted",
            "--ro-bind-try", "/etc/pki/ca-trust/extracted", "/etc/pki/ca-trust/extracted",
            "--ro-bind-try", "/etc/pki/tls/certs", "/etc/pki/tls/certs",
            "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--tmpfs", "/sys",
            "--dir", "/run", "--dir", "/test", "--ro-bind", str(binary), str(DAEMON),
            *mounts, "--ro-bind", str(Path(__file__).resolve()), "/test/regression.py",
            "--bind", work, str(WORK), "--chdir", str(WORK), "--clearenv",
            "--setenv", "PATH", "/usr/bin:/bin", "--setenv", "TZ", "America/Los_Angeles",
            "--setenv", "HOME", str(WORK), "--setenv", "LANG", "C.UTF-8",
            "--setenv", "HB_REVIEW", "private",
            "/usr/bin/python3", "-I", "-B", "-u", "/test/regression.py", "--inside", *cases,
        ]
        reply = subprocess.run(cmd, timeout=180)
        if (Path(work) / "complete").is_file() and reply.returncode in (0, 1, 2):
            return reply.returncode
        print("Isolated session failed to finish.", file=sys.stderr)
        return 2


class Regression(Exception):
    pass


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def expect(condition, message):
    if not condition:
        raise Regression(message)


def wait_until(test, seconds=4):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if test():
            return True
        time.sleep(0.025)
    return bool(test())


class Profile:
    def __init__(self, config=None):
        self.root = Path(tempfile.mkdtemp(dir=WORK))
        self.home = self.root / "home"
        self.data = self.root / "data/happy-bot"
        self.units = self.root / "config/systemd/user"
        self.runtime = self.root / "run/happy-bot"
        self.log = self.root / "daemon.log"
        self.env = dict(os.environ, PATH=f"{self.root}/bin:/usr/bin:/bin")
        for k, folder in [
            ("HOME", "home"), ("XDG_RUNTIME_DIR", "run"),
            ("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
            ("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache"),
        ]:
            (self.root / folder).mkdir(mode=0o700)
            self.env[k] = str(self.root / folder)
        settings = self.root / "config/happy-bot/config.json"
        for folder in [self.home / "Documents", self.data, self.units, self.root / "bin", settings.parent]:
            folder.mkdir(mode=0o700, parents=True)
        settings.write_text(json.dumps(config or {}))
        self.stub("notify-send", 'echo "$*" >> "$HOME/notices"')
        self.stub("systemctl", 'echo "$*" >> "$HOME/manager"')

    def stub(self, name, body):
        path = self.root / "bin" / name
        path.write_text("#!/bin/bash\n" + body + "\n")
        path.chmod(0o700)

    @contextmanager
    def running(self):
        with self.log.open("ab") as log:
            process = subprocess.Popen(
                [DAEMON, "--foreground", "--port", "0"], env=self.env, cwd=self.root,
                stdout=log, stderr=subprocess.STDOUT,
            )
        try:
            metadata = self.runtime / "daemon.json"

            def ready():
                require(process.poll() is None, "Daemon exited during startup")
                return metadata.exists() and json.loads(metadata.read_text())["pid"] == process.pid

            require(wait_until(ready, 8), "Startup timeout")
            self.base = json.loads(metadata.read_text())["base_url"]
            self.key = (self.runtime / "token").read_text().strip()
            yield self
        finally:
            process.terminate()
            try:
                process.wait(4)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()

    def response(self, path, body=None, method=None):
        req = urllib.request.Request(
            self.base + path, None if body is None else json.dumps(body).encode(),
            headers={"Content-Type": "application/json", "Authorization": "Bearer " + self.key},
            method=method,
        )
        try:
            return urllib.request.urlopen(req, timeout=14)
        except urllib.error.HTTPError as error:
            return error

    def api(self, path, body=None, method=None, *, allow_failure=False):
        with self.response(path, body, method) as response:
            obj = json.load(response)
        if not allow_failure:
            require(obj.get("ok"), f"{path} failed with {obj.get('error')}")
        return obj

    def settings(self):
        return self.api("/settings")["settings"]

    def put(self, settings):
        return self.api("/settings", {"settings": settings}, "PUT")

    def ask(self, text, *, seen=None, **kwargs):
        events = []
        with self.response("/ask", dict(message=text, **kwargs)) as response:
            for line in response:
                if not line.startswith(b"data:"):
                    continue
                event = json.loads(line[5:])
                events.append(event)
                if event["type"] == "approval_required":
                    # Only the scripted tools in H02, H09 and H10 can request approval.
                    allowed = event.get("tool") in ("copy_path", "undo_change", "save_routine", "draft_mail")
                    self.api("/approve", {"id": event["id"], "decision": "allow" if allowed else "deny"})
                if seen:
                    seen(event)
        return events


@contextmanager
def model(*steps, omit_usage=False):
    script = list(steps)

    class Loopback(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def write_json(self, obj):
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps(obj).encode())

        def do_GET(self):
            self.write_json({"data": [{"id": "demo", "context_length": 32768}]})

        def do_POST(self):
            request = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
            if self.path != "/v1/chat/completions":
                self.write_json({"capabilities": ["tools"]})
                return
            if omit_usage and "stream_options" in request:
                self.send_error(400, "Unsupported field stream_options")
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            step = script.pop(0) if script else "Answer."
            if isinstance(step, tuple):
                name, args = step
                delta = {"tool_calls": [{
                    "index": 0, "id": f"call_{len(script)}", "type": "function",
                    "function": {"name": name, "arguments": json.dumps(args)},
                }]}
                finish = "tool_calls"
            else:
                delta, finish = {"content": step}, "stop"
            obj = {"choices": [{"delta": delta, "finish_reason": finish}]}
            if not omit_usage:
                obj["usage"] = {"prompt_tokens": 30, "completion_tokens": 2, "total_tokens": 32}
            self.wfile.write(("data: " + json.dumps(obj) + "\n\ndata: [DONE]\n\n").encode())

    with ThreadingHTTPServer(("127.0.0.1", 0), Loopback) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield {"models": {"Demo": {
                "provider": "openai_compatible", "model": "demo", "context_window": 32768,
                "base_url": f"http://127.0.0.1:{server.server_port}/v1",
            }}}
        finally:
            server.shutdown()
            thread.join(2)


def answered(events):
    return any(e.get("stop") == "answered" for e in events)


def h01():
    """Removing a nonexistent Rust installation leaves a different install alone."""
    script = Path("/test/uninstall.sh")
    require(script.exists() and os.getuid() != 0, "Need scripts/uninstall.sh and a desktop user")
    profile = Profile()
    require(profile.home.resolve().is_relative_to(WORK), "Uninstaller needs a temporary home")
    cli = profile.home / ".local/bin/happy-bot"
    cli.parent.mkdir(parents=True)
    cli.write_text('#!/bin/bash\necho "$*" >> "$HOME/calls"\nexit 0\n')
    cli.chmod(0o700)
    timer = profile.units / "happy-bot-routine-demo-schedule.timer"
    timer.write_text("[Unit]\nX-HappyBot=yes\n[Timer]\nOnCalendar=daily\n")
    # The script is mounted read-only and confined to a synthetic profile.
    # The CLI and user service manager record their arguments here.
    profile.stub("kbuildsycoca6", "exit 0")
    result = subprocess.run(["/bin/bash", script], cwd=profile.root, env=profile.env,
                            capture_output=True, text=True, timeout=15)
    calls = profile.home / "calls"
    expect(timer.exists() and cli.exists() and not calls.exists() and not (profile.home / "manager").exists(),
           "The uninstaller touched a foreign installation or its service manager.")
    require(result.returncode == 0 and "Nothing changed" in result.stdout, "Uninstaller did not confirm a clean no-op")


def h02():
    """Undo leaves a replacement file alone."""
    profile = Profile()
    source = profile.home / "Documents/source.txt"
    destination = profile.home / "Documents/copy.txt"
    source.write_text("original")
    profile.stub("gio", '''
if [[ "$1" == trash && "$2" == -- && "$3" == "$HOME/Documents/copy.txt" ]]; then
    mv -- "$3" "$HOME/test-trash"
else
    exit 1
fi''')
    steps = [("copy_path", {"source": str(source), "destination": str(destination)}),
             "Copied.", ("undo_change", {}), "Done."]
    with model(*steps) as tool_model:
        settings = profile.root / "config/happy-bot/config.json"
        settings.write_text(json.dumps(tool_model))
        with profile.running() as bot:
            bot.ask("Copy the fixture.")
            require(destination.read_text() == "original", "Copy did not finish")
            destination.rename(source.with_name("preserved.txt"))
            destination.write_text("replacement")
            events = bot.ask("Undo the copy.")
            require(any(e["type"] == "tool_result" for e in events), "No undo result")
            expect(destination.is_file() and destination.read_text() == "replacement",
                   "The replacement was sent to the simulated trash.")


def h03():
    """A stale unrelated save keeps a new remembered fact."""
    with Profile().running() as bot:
        old = bot.settings()
        bot.api("/memory", {"action": "add", "fact": "I like tea", "local_only": True, "prompt": ""})
        recorded = bot.api("/memory")["facts"]
        require(len(recorded) == 1, "No memory was added")
        old["agent"]["max_steps"] = 20
        result = bot.api("/settings", {"settings": old}, "PUT", allow_failure=True)
        kept = bot.api("/memory")["facts"]
        expect(kept == recorded, "Fact lost after an unrelated save.")
        require(result["ok"] or result.get("code") in {"conflict", "stale"}, "Unexpected error")


def h04():
    """A stale client cannot silently reverse an earlier settings edit."""
    with Profile().running() as bot:
        initial = bot.settings()
        initial["agent"]["max_steps"] = 20
        initial["agent"]["command_timeout_seconds"] = 60
        bot.put(initial)
        first, second = bot.settings(), bot.settings()
        require(first["agent"]["max_steps"] != 100, "Choose another test value")
        first["agent"]["max_steps"] = 100
        second["agent"]["command_timeout_seconds"] = 300
        bot.put(first)
        require(bot.settings()["agent"]["max_steps"] == 100, "Initial edit did not apply")
        result = bot.api("/settings", {"settings": second}, "PUT", allow_failure=True)
        actual = bot.settings()["agent"]
        if not result["ok"]:
            require(result.get("code") in ("conflict", "stale"), "Unexpected save error")
            expect(actual["max_steps"] == 100, "Rejected save changed the first choice.")
            return
        expect((actual["max_steps"], actual["command_timeout_seconds"]) == (100, 300),
               f"Both saves succeeded, got {actual['max_steps']} steps and "
               f"{actual['command_timeout_seconds']} seconds.")


def h05():
    """Concurrent successful storage changes all remain registered."""
    kinds = ("voices", "generated", "history", "backups")
    for _ in range(4):
        with Profile().running() as bot, ThreadPoolExecutor(4) as pool:
            barrier = threading.Barrier(len(kinds), timeout=4)

            def change(feature):
                destination = bot.home / feature
                destination.mkdir()
                barrier.wait()
                return bot.api("/storage", {"kind": feature, "folder": str(destination)},
                               allow_failure=True)

            responses = list(pool.map(change, kinds))
            successful = {k for k, result in zip(kinds, responses) if result["ok"]}
            require(successful, "No storage changes completed")
            records = json.loads((bot.root / "config/happy-bot/feature-locations.json").read_text())
            missing = sorted(successful.difference(records))
            expect(not missing, f"Location records missing for successful saves {missing}.")
            if "history" in successful:
                history = bot.api("/conversations", allow_failure=True)
                expect(history["ok"], "History became unavailable after a successful move.")


def h06():
    """A rejected storage move cannot run at next login."""
    with model() as cfg:
        profile = Profile(cfg)
        dest = profile.home / "new"
        target = dest / f"HappyBotData-{os.getuid()}" / "history/conversations"
        target.mkdir(parents=True)
        with profile.running() as bot:
            result = bot.api("/storage", {"kind": "history", "folder": str(dest)}, allow_failure=True)
            require(result.get("code") == "invalid", "Expected a destination conflict")
            require(answered(bot.ask("New synthetic chat")), "Chat failed")
            require(any((bot.data / "conversations").glob("*.json")), "No saved chat")
            target.rmdir()
        with profile.running():
            expect(not any(target.glob("*.json")), "A rejected destination received the new chat.")
            require(any((profile.data / "conversations").glob("*.json")), "Chat became unavailable")


def h07():
    """A full backup excludes memory-only conversations."""
    with model() as cfg, Profile(dict(cfg, history_days=0)).running() as bot:
        require(answered(bot.ask("Disabled history")), "Chat failed")
        require(not list((bot.data / "conversations").glob("*.json")), "Unexpected file on disk")
        expect(not bot.api("/export")["data"]["conversations"], "Backup included a temporary chat.")


def h08():
    """Imported routines replace the active unit files."""
    with Profile().running() as bot:
        settings = bot.settings()
        settings["routines"] = {"old": {"request": "Read the calendar", "schedule": "daily"}}
        bot.put(settings)
        require(list(bot.units.glob("*-old-*.timer")), "No initial timer")
        archive = bot.api("/export")["data"]
        archive["settings"]["routines"] = {"new": {"request": "Check mail", "schedule": "daily"}}
        bot.api("/import", {"data": archive})
        require(list(bot.settings()["routines"]) == ["new"], "Import did not change settings")
        expect(wait_until(lambda: list(bot.units.glob("*-new-*.timer")) and
                          not list(bot.units.glob("*-old-*.timer")), 1.5),
               "Saved routine is new, installed timer is still old.")


def h09():
    """Cancellation does not create a false tool history."""
    routine = ("save_routine", {"name": "inbox", "request": "Summarize mail", "schedule": "daily"})
    with model(routine, "Saved.") as cfg:
        bot = Profile(cfg)
        bot.stub("systemctl", '''
echo "$*" >> "$HOME/manager"
if [[ "$2" == daemon-reload ]]; then
    touch "$HOME/starting"
    for i in {1..200}; do
        [[ -e "$HOME/release" ]] && break
        sleep 0.03
    done
fi
exit 0''')
        ids = []

        def on_event(event):
            if event["type"] == "start":
                ids.append(event["conversation_id"])

        with bot.running(), ThreadPoolExecutor(1) as pool:
            request = pool.submit(bot.ask, "Save a daily routine", seen=on_event)
            try:
                require(wait_until((bot.home / "starting").exists) and ids, "Tool did not start")
                cancel = bot.api("/cancel", {"conversation_id": ids[0]})
                require(cancel["cancelled"], "Cancellation did not reach the active turn")
                wait_until(request.done, 1)
            finally:
                (bot.home / "release").touch()
            request.result(timeout=10)
            manager = bot.home / "manager"
            enabled = wait_until(lambda: "enable --now" in manager.read_text(), 1)
            saved = "inbox" in bot.settings()["routines"]
            messages = bot.api("/export")["data"]["conversations"][0]["messages"]
            denied = any(item.get("role") == "tool" and "Not run" in item.get("text", "")
                         for item in messages)
            expect(not ((enabled or saved) and denied),
                   f"History says not run, saved={saved}, enable requested={enabled}.")


def h10():
    """A reply draft addresses Reply-To when the sender supplies one."""
    incoming = (
        b"Subject: Picnic\r\nFrom: Events <notice@example.invalid>\r\n"
        b"Reply-To: Team <team@example.invalid>\r\nMessage-ID: <demo@example.invalid>\r\n"
        b"Date: Fri, 18 Dec 2026 10:33:00 +0000\r\n\r\nMeet at noon.\r\n"
    )
    saved = []

    class Inbox(socketserver.StreamRequestHandler):
        def handle(self):
            self.connection.settimeout(8)
            self.wfile.write(b"* OK fixture\r\n")
            while line := self.rfile.readline():
                tag, command = line.rstrip().split(b" ", 1)
                if command.startswith(b"UID FETCH"):
                    prefix = b"* 1 FETCH (UID 7 BODY[] {%d}\r\n" % len(incoming)
                    self.wfile.write(prefix + incoming + b")\r\n")
                elif command.startswith(b"APPEND"):
                    length = int(re.search(rb"\{(\d+)\}", command)[1])
                    self.wfile.write(b"+ go ahead\r\n")
                    saved.append(self.rfile.read(length))
                    self.rfile.readline()
                elif command.startswith(b"LIST"):
                    self.wfile.write(b'* LIST (\\Drafts) "/" "Drafts"\r\n')
                self.wfile.write(tag + b" OK fixture\r\n")
                if command.startswith(b"LOGOUT"):
                    return

    draft = ("draft_mail", {"reply_to": "7", "text": "Noon works."})
    with socketserver.ThreadingTCPServer(("127.0.0.1", 0), Inbox) as server, model(draft) as cfg:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            cfg["pim"] = {"mail": {
                "imap_host": "127.0.0.1", "imap_port": server.server_address[1], "imap_security": "ssl",
                "smtp_host": "127.0.0.1", "smtp_port": 9, "user": "me@example.invalid",
                "address": "me@example.invalid", "read_only": False, "password": "synthetic",
            }}
            bot = Profile(cfg)
            bot.env["HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK"] = "1"
            with bot.running():
                bot.ask("Make a reply draft for message 7.")
            require(len(saved) == 1, "The loopback inbox did not receive one draft")
            recipient = BytesParser().parsebytes(saved[0])["To"]
            expect(parseaddr(recipient)[1] == "team@example.invalid", f"Draft addressed {recipient}.")
        finally:
            server.shutdown()
            thread.join(2)


def h11():
    """A bad task file cannot block an unrelated overdue alarm."""
    for broken in [False, True]:
        bot = Profile({"personal": {"todo_file": "~/Documents/To-do.md"}})
        (bot.home / "Documents/To-do.md").write_bytes(b"\xff" if broken else b"")
        entries = [
            {"id": "task-1", "kind": "reminder", "text": "", "when": "2026-01-01T00:00:00Z",
             "task": ["foo", "2025-12-31 16:00"]},
            {"id": "alarm-2", "kind": "alarm", "text": "Later alarm", "when": "2026-01-01T00:01:00Z"},
        ]
        (bot.data / "reminders.json").write_text(json.dumps(entries))
        notices = bot.home / "notices"
        with bot.running():
            fired = wait_until(lambda: notices.exists() and "Later alarm" in notices.read_text(), 3)
            if broken:
                expect(fired, "Alarm missed the 3 s check with an unreadable task list.")
            else:
                require(fired, "Control alarm did not fire")


def h12():
    """A paid model with unreported usage cannot spend silently under a cap."""
    for missing in (False, True):
        with model(omit_usage=missing) as cfg:
            cfg["models"]["Demo"].update(input_price=1000.0, output_price=1000.0, monthly_cap=0.02)
            with Profile(cfg).running() as bot:
                first, second = bot.ask("First"), bot.ask("Second")
                if not missing:
                    require(answered(first) and not answered(second) and
                            bot.api("/spend")["total_cost"] > 0.02, "Control did not trip cap")
                    continue
                spent = bot.api("/spend")
                notice = any(event["type"] == "notice" and "unknown" in event["message"]
                             for event in first)
                expect(answered(first) and not answered(second) and notice and
                       spent["total_cost"] is None and spent["models"]["Demo"].get("unreported_requests") == 1,
                       "Missing usage must warn, mark costs unknown and suspend capped requests.")


def h13():
    """Unknown picture charges stop a capped request before service lookup."""
    month = datetime.datetime.now().strftime("%Y-%m")
    for cost in (12, "unknown"):
        pic = {"url": "https://generator.example.invalid", "own_server": False, "service": "openai",
               "model": "demo", "enabled": True, "price": 1, "monthly_cap": 10, "api_key": "synthetic"}
        bot = Profile({"pictures": pic})
        ledger = {month: {"pictures:openai:demo": {"cost": cost}}}
        (bot.data / "spend.json").write_text(json.dumps(ledger))
        with bot.running():
            result = bot.api("/pictures/make", {"prompt": "Square", "size": "square", "as_written": True},
                             allow_failure=True)
            for _ in range(40):
                if result.get("state") != "working":
                    break
                time.sleep(0.1)
                result = bot.api("/pictures/make", allow_failure=True)
            error = result.get("error", "").lower()
            require(error, "Expected a limit or service error")
            if cost == 12:
                require("limit" in error, "Over-limit control failed")
            else:
                expect("generator.example.invalid" not in error,
                       "Tried to reach the image service with unknown charges.")
                require(any(s in error for s in ("spend", "limit", "cost", "usage", "accounting")),
                        "Unexpected picture failure")


def h14():
    """Changing models during attachment extraction cannot strand the chat."""
    with model() as cfg:
        profile = Profile(cfg)
        pdf = profile.home / "Documents/fixture.pdf"
        pdf.write_bytes(b"%PDF-1.4 demo")
        profile.stub("pdftotext", '''
cat >/dev/null
touch "$HOME/reading"
for i in {1..250}; do
    [[ -f "$HOME/done" ]] && break
    sleep 0.02
done
echo "Sample document"''')
        with profile.running() as bot, ThreadPoolExecutor(1) as pool:
            first = bot.ask("First")
            require(answered(first), "Initial turn failed")
            cid = next(e["conversation_id"] for e in first if e["type"] == "start")
            settings = bot.settings()
            reply = pool.submit(
                bot.ask, "Second", conversation_id=cid, attachments=[str(pdf)],
                attachment_digests=[hashlib.sha256(pdf.read_bytes()).hexdigest()],
            )
            try:
                require(wait_until((bot.home / "reading").exists), "No PDF helper")
                update = bot.api("/settings", {
                    "settings": dict(settings, models={}, model_order=[], active_model=""),
                }, "PUT", allow_failure=True)
            finally:
                (bot.home / "done").touch()
            second = reply.result(timeout=12)
            if update["ok"]:
                # This is an intentional restoration of the previous models.
                settings["_revision"] = bot.settings()["_revision"]
                bot.put(settings)
            followup = bot.ask("Third", conversation_id=cid)
            terminal = any(e["type"] in ("error", "done") for e in second)
            panicked = "panicked at" in bot.log.read_text()
            expect(terminal and answered(followup) and not panicked,
                   f"Terminal event={terminal}, follow-up answered={answered(followup)}, panic={panicked}.")


def m21():
    """A long answer reopens intact after restart."""
    answer = "abc " * 5009 + "ENDMARK!"
    with model(answer) as cfg:
        profile = Profile(cfg)
        with profile.running() as bot:
            events = bot.ask("Long reply fixture")
            live = "".join(e["text"] for e in events if e["type"] == "text_delta")
            require(answered(events) and live == answer, "Incomplete live reply")
            cid = next(e["conversation_id"] for e in events if e["type"] == "start")
        with profile.running() as bot:
            events = bot.api("/conversation?id=" + cid)["events"]
            replay = "".join(e["text"] for e in events if e["type"] == "text_delta")
            expect(replay == answer, f"Streamed {len(answer)} characters, replayed {len(replay)}.")


CHECKS = {f.__name__.upper(): f for f in [h01, h02, h03, h04, h05, h06, h07, h08, h09, h10, h11, h12, h13, h14, m21]}


def main(args):
    if not args or args[0] in ("-h", "--help"):
        print(__doc__)
        for name, test in CHECKS.items():
            print(name, test.__doc__)
        return 0 if args else 2
    selected = [name.upper() for name in args[1:]] or list(CHECKS)
    if any(name not in CHECKS for name in selected):
        print("Choose from", *CHECKS, file=sys.stderr)
        return 2
    if args[0] != "--inside":
        return isolated(Path(args[0]).expanduser().resolve(), selected)
    if (os.environ.get("HB_REVIEW") != "private" or Path.cwd() != WORK or
            Path(__file__).resolve() != Path("/test/regression.py")):
        print("Run through the normal isolated launcher.", file=sys.stderr)
        return 2
    os.umask(0o077)
    bad, inconclusive = 0, 0
    for name in selected:
        try:
            CHECKS[name]()
        except Regression as e:
            bad += 1
            print(name, "REPRODUCED", e)
        except Exception as e:
            inconclusive += 1
            print(name, "INCONCLUSIVE", type(e).__name__, e)
        else:
            print(name, "PASS", CHECKS[name].__doc__)
    print(f"{len(selected)} checks, {bad} reproduced, {inconclusive} inconclusive")
    (WORK / "complete").touch()
    return 2 if inconclusive else int(bad > 0)


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (OSError, subprocess.SubprocessError) as e:
        print("Isolation failed", e, file=sys.stderr)
        sys.exit(2)
