"""Synthetic integration tests. Run in the mount and network namespace from search.sh."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import threading
import time

HOME = Path("/guest/home")
CONFIG = Path("/guest/config/happy-bot/config.json")
FIRST = HOME / "Documents/Café tax return 2025.pdf"
SECOND = HOME / "Documents/tax previous return 2024.pdf"
SECRET = "synthetic-credential"
QUOTED = 'synthetic-"quoted"\\secret'
ARGUMENTS = {"needle": "tax return", "category": {"years": [2024, 2025]}, "limit": 8}


def stdio():
    def frame(ident, result):
        print(json.dumps({"jsonrpc": "2.0", "id": ident, "result": result}), flush=True)

    assert os.environ["PRIVATE_MARKER"] == SECRET
    assert not CONFIG.exists()
    assert not Path("/guest/data/happy-bot/conversations/marker").exists()
    assert not Path(sys.argv[2]).exists()
    assert json.loads(input())["method"] == "initialize"
    frame(1, {"protocolVersion": "2025-06-18", "capabilities": {}})
    assert json.loads(input())["method"] == "notifications/initialized"
    request = json.loads(input())
    if request["method"] == "tools/list":
        frame(2, {"tools": [{"name": "lookup", "description": "Search documents by name",
                             "inputSchema": {"type": "object", "properties": {
                                 "needle": {"type": "string"}, "count": {"type": "integer"}},
                                 "required": ["needle"]}}]})
        return
    assert request["method"] == "tools/call"
    params = request["params"]
    query = params["arguments"]["needle"]
    if query == "stall":
        time.sleep(15)
    if query == "oversize":
        # One byte past the 16 MiB reply limit shared with the reference.
        frame(2, {"content": [{"type": "text", "text": "x" * 16_777_216}]})
        return
    if query == "error":
        frame(2, {"isError": True, "content": [{"type": "text", "text": SECRET}]})
        return
    if query == "document":
        assert params == {"name": "lookup", "arguments": {"needle": "document", "count": 8}}
    else:
        assert params == {"name": "lookup", "arguments": ARGUMENTS}
    frame(2, {"structuredContent": {"results": [
        {"uri": FIRST.as_uri()}, {"path": str(FIRST)}, {"path": str(CONFIG)},
        {"path": str(SECOND), "snippet": SECRET}, {"path": str(SECOND)}, {"path": "/proc/self/status"}]}})
    time.sleep(15)  # successful completion must also release a persistent child


class Index(BaseHTTPRequestHandler):
    calls = []
    def log_message(self, *args):
        pass

    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.calls.append((self.path, data["method"]))
        assert self.headers["Authorization"] == f"Bearer {SECRET}"
        assert self.headers["MCP-Protocol-Version"] == "2025-06-18"
        if self.path == "/redirect":
            self.send_response(307)
            self.send_header("Location", "/never")
            self.end_headers()
            return
        if data["method"] != "initialize":
            assert self.headers["Mcp-Session-Id"] == "test-session"
        if data["method"] == "notifications/initialized":
            self.send_response(202)
            self.end_headers()
            return
        call = data["method"] == "tools/call"
        if call:
            assert data["params"] == {"name": "lookup", "arguments": ARGUMENTS}
        result = {"content": [{"type": "text", "text": str(FIRST)}]} if call else {"capabilities": {}}
        body = json.dumps({"jsonrpc": "2.0", "id": data["id"], "result": result})
        sse = call and self.path == "/sse"
        if sse:
            body = 'data: {"method":"progress"}\n\ndata: ' + body + "\n\n"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream" if sse else "application/json")
        self.send_header("Mcp-Session-Id", "test-session")
        self.end_headers()
        self.wfile.write(body.encode())

    def do_DELETE(self):
        assert self.headers["Mcp-Session-Id"] == "test-session"
        self.calls.append((self.path, "close"))
        self.send_response(204)
        self.end_headers()


def cli(*args, ok=True):
    result = subprocess.run(["happy-bot", *args], capture_output=True, text=True, timeout=8)
    assert SECRET not in result.stderr + result.stdout
    assert (result.returncode == 0) == ok, (args, result.stderr)
    return json.loads(result.stdout) if ok else result.stderr


@contextmanager
def daemon(server, *, builtin=False, extra=None, changes=False):
    role = {"server": "index", "tool": "find_files"} if builtin else {
        "server": "index", "tool": "lookup", "query_argument": "needle",
        "arguments": {**ARGUMENTS, "needle": "overridden"}}
    data = json.dumps({"tool_servers": {"index": {"read_only": True, **server}}, "roles": {"file_search": role},
                       "agent": {"local_only": True}})
    CONFIG.write_text(data)
    child = subprocess.Popen(["happy-bot-daemon", "--foreground", "--port", "0"],
                             env={**os.environ, **(extra or {})}, stderr=subprocess.PIPE)
    try:
        state = Path(os.environ["XDG_RUNTIME_DIR"]) / "happy-bot/daemon.json"
        for _ in range(300):
            if state.is_file():
                break
            assert child.poll() is None
            time.sleep(.01)
        assert state.exists()
        yield
    finally:
        child.terminate()
        _, errors = child.communicate(timeout=3)
        assert child.returncode == 0 and SECRET.encode() not in errors
        if not changes:
            assert CONFIG.read_text() == data


def builtin(index):
    return daemon({"command": "/unused/happy-bot", "args": ["file-index-serve", "--index", index]}, builtin=True)


def check_native():
    with builtin("folders"):
        assert cli("search", "tax return")["hits"][0]["location"] == str(FIRST)
        assert cli("search", "missing")["hits"] == []
    print("PASS explicit folder search")
    if shutil.which("plocate") and shutil.which("plocate-build"):
        Path("/var/lib/plocate").mkdir(parents=True)
        db = Path("/var/lib/plocate/plocate.db")
        paths = HOME / ".paths"
        paths.write_text(f"{FIRST}\n{SECOND}\n{CONFIG}\n")
        subprocess.run(["plocate-build", "-p", "-l", "0", paths, db], check=True)
        original = db.read_bytes()
        with builtin("locate"):
            assert cli("search", "tax return")["hits"][0]["location"] == str(FIRST)
            assert cli("search", "missing")["hits"] == []
            assert db.read_bytes() == original
            db.unlink()
            assert "index" in cli("search", "tax", ok=False)
        print("PASS plocate read, miss and missing database")
    else:
        print("SKIP plocate tools unavailable")
    baloo = next((p for p in Path("/usr/lib").glob("**/kf6/baloo_file") if p.is_file()), None)
    if baloo and shutil.which("balooctl6") and shutil.which("baloosearch6"):
        Path("/guest/config/baloofilerc").write_text(
            "[Basic Settings]\nIndexing-Enabled=true\n[General]\nfolders=/guest/home/\nonly basic indexing=true\n")
        indexer = subprocess.Popen([baloo], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5)
            subprocess.run(["balooctl6", "index", FIRST, SECOND], check=True, timeout=10)
            with builtin("kde"):
                for _ in range(30):
                    if any(h["location"] == str(FIRST) for h in cli("search", "tax return")["hits"]):
                        break
                    time.sleep(.1)
                else:
                    raise AssertionError("Baloo did not return the seeded file")
            print("PASS Baloo read in private D-Bus")
        finally:
            indexer.terminate()
            indexer.wait(timeout=5)
    else:
        print("SKIP Baloo tools unavailable")


def check_mcp():
    token = str(Path(os.environ["XDG_RUNTIME_DIR"]) / "happy-bot/token")
    with daemon({"command": sys.executable, "args": ["-IB", "/test.py", "stdio", token],
                 "env": {"PRIVATE_MARKER": SECRET, "QUOTED": QUOTED}}):
        assert cli("status")["services"]["file_search"]["eligible"]
        assert "private" in cli("search", f"report {QUOTED}", ok=False)
        assert [h["location"] for h in cli("search", "tax return")["hits"]] == [str(FIRST), str(SECOND)]
        assert len(cli("search", "--limit", "1", "tax return")["hits"]) == 1
        for query in ("oversize", "error", "stall"):
            assert "index" in cli("search", query, ok=False)
        assert cli("status")["status"] == "idle"
        assert cli("search", "tax return")["hits"]
    print("PASS isolated stdio, typed role arguments, redaction, size limit and deadline")
    with ThreadingHTTPServer(("127.0.0.1", 0), Index) as index:
        thread = threading.Thread(target=index.serve_forever, daemon=True)
        thread.start()
        base = f"http://localhost:{index.server_port}"
        server = {"headers": {"Authorization": f"Bearer {SECRET}"}}
        try:
            for path in ("/json", "/sse"):
                Index.calls.clear()
                with daemon({**server, "url": base + path}):
                    assert cli("status")["services"]["file_search"]["eligible"] and not Index.calls
                    assert "private" in cli("search", SECRET, ok=False)
                    assert not Index.calls
                    assert cli("search", "tax return")["hits"][0]["location"] == str(FIRST)
                assert Index.calls == [(path, method) for method in (
                    "initialize", "notifications/initialized", "tools/call", "close")]
            Index.calls.clear()
            with daemon({**server, "url": base + "/redirect"}):
                cli("search", "tax return", ok=False)
            assert Index.calls == [("/redirect", "initialize")]
            Index.calls.clear()
            for cfg in ({"enabled": False}, {"read_only": False}, {"tools": ["different"]},
                        {"url": "https://example.invalid/mcp"}):
                with daemon({**server, "url": base + "/json", **cfg}):
                    state = cli("status")
                    assert state["setup"]["file_search"] and not state["services"]["file_search"]["eligible"]
                    cli("search", "tax return", ok=False)
            assert not Index.calls
            print("PASS HTTP, SSE, session cleanup, redirect refusal and policy")
        finally:
            index.shutdown()
            thread.join()


def request(path, **body):
    data = dict(operation="request", path=path, method="POST" if body else "GET", body=body)
    p = subprocess.run(["happy-bot", "ui-request"], input=json.dumps(data), capture_output=True,
                       text=True, check=True, timeout=9)
    assert SECRET not in p.stderr + p.stdout
    return json.loads(p.stdout)


def check_setup():
    token = str(Path(os.environ["XDG_RUNTIME_DIR"]) / "happy-bot/token")
    found = HOME / ".codex/config.toml"
    found.parent.mkdir()
    launch = (f'[mcp_servers.documents]\ncommand = "{sys.executable}"\n'
              f'args = ["-IB","/test.py","stdio","{token}"]\n'
              f'[mcp_servers.documents.env]\nPRIVATE_MARKER = "{SECRET}"\n')
    found.write_text(launch)
    with daemon({"command": "happy-bot", "args": ["file-index-serve", "--index", "folders"]},
                builtin=True, changes=True):
        choices = request("/search/choices", role="file_search")["choices"]
        assert choices[0]["id"] == "connected:index" and choices[0]["recommended"]
        assert any(c["id"].startswith("found:") for c in choices)
        assert not request("/search/choices", role="web_search")["choices"]
        candidate = request("/tools/discover")["servers"][0]
        assert candidate["name"] == "documents" and candidate["env_names"] == ["PRIVATE_MARKER"]
        found.write_text(launch.replace(SECRET, "changed"))
        before = CONFIG.read_bytes()
        assert not request("/tools/import", **candidate, read_only=True)["ok"]
        assert not request("/search/use", role="web_search", choice="suggested:purili")["ok"]
        assert CONFIG.read_bytes() == before
        found.write_text(launch)
        assert request("/tools/import", **candidate, read_only=True)["ok"]
        assert not request("/tools/scan", scan=True)["servers"]
        info = request("/tools/servers?name=documents")["servers"][0]
        assert not info["error"] and info["proposals"][0]["config"]["query_argument"] == "needle", info
        selected = request("/search/use", role="file_search", choice="connected:documents")
        assert selected["ok"], selected.get("error")
        assert selected["settings"]["roles"]["file_search"]["arguments"] == {"count": 8}
        assert len(cli("search", "document")["hits"]) == 2
        assert request("/search/use", role="file_search", choice="builtin:folders")["ok"]
        assert json.loads(CONFIG.read_text())["tool_servers"]["documents"]["env"]["PRIVATE_MARKER"] == SECRET
        assert cli("search", "tax return")["hits"]
        assert cli("tools", "list")["servers"]
        assert cli("role", "set", "file_search", "documents", "lookup")["ok"]
        assert cli("role", "clear", "file_search")["ok"]
        assert cli("tools", "set", "documents", "--enabled", "no")["ok"]
        assert not cli("settings")["settings"]["tool_servers"]["documents"]["enabled"]
        assert cli("tools", "remove", "documents")["ok"]
        entry = cli("tools", "discover")["servers"][0]
        assert cli("tools", "import", "documents", "--launch-id", entry["launch_id"],
                   "--as", "imported", "--read-only")["ok"]
        assert cli("settings")["settings"]["tool_servers"]["imported"]["read_only"]
    print("PASS setup, discovery, stale import refusal, tool arguments, Local Only and source replacement")


if __name__ == "__main__":
    if sys.argv[1:2] == ["stdio"]:
        stdio()
    else:
        assert Path.cwd() == Path("/guest") and Path.home() == HOME and Path(__file__) == Path("/test.py")
        CONFIG.parent.mkdir()
        FIRST.parent.mkdir()
        FIRST.touch()
        SECOND.touch()
        private = Path("/guest/data/happy-bot/conversations/marker")
        private.parent.mkdir(parents=True)
        private.touch()
        check_native()
        check_mcp()
        check_setup()
