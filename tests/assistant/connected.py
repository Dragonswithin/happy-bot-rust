"""End-to-end tests for connected app discovery, use, and opt-in tool sharing."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess
import threading

assert Path.home() == Path.cwd() / "home"
secret = "value-for-test-only"


def run(*args, data=""):
    result = subprocess.run(["happy-bot", *args], input=data, capture_output=True, check=True, text=True, timeout=15)
    assert secret not in result.stdout + result.stderr
    return result.stdout


def call(path, method="GET", **body):
    return json.loads(run("ui-request", data=json.dumps(dict(
        operation="request", method=method, path=path, body=body))))


def update(config):
    data = call("/settings", "PUT", settings=config)
    assert data["ok"], data.get("error")
    return data["settings"]


def pipe(server, name, args):
    messages = [dict(jsonrpc="2.0", method=method, id=i, params=payload) for i, (method, payload)
                in enumerate([("initialize", {}), ("tools/list", {}),
                              ("tools/call", {"name": name, "arguments": args})])]
    text = "bad\n" + "".join(json.dumps(m) + "\n" for m in messages)
    rows = [json.loads(line) for line in run(*server, data=text).splitlines()]
    assert len(rows) == 4 and rows[0]["error"]["code"] == -32700
    assert rows[1]["result"]["capabilities"] == {"tools": {}}
    return rows[2], rows[3]["result"]


class Tool(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        frame = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        method = frame["method"]
        assert self.headers["Authorization"] == "Bearer " + secret
        if method == "initialize":
            out = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}}
        elif method == "tools/list":
            schema = dict(type="object", properties={"q": {"type": "string"}}, required=["q"])
            out = {"tools": [dict(name=n, inputSchema=schema) for n in ("lookup", "hidden", "search")]}
        elif method == "tools/call":
            assert frame["params"]["name"] in ("lookup", "search")
            assert frame["params"]["arguments"] == {"q": "demo"}
            self.server.calls.append((self.path, frame["params"]["name"]))
            out = {"content": [{"type": "text", "text": "Fixture match 123"}]}
        else:
            assert method == "notifications/initialized"
            self.send_response(202)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(dict(jsonrpc="2.0", id=frame["id"], result=out)).encode())


original = call("/settings")["settings"]
file = Path.home() / "Documents" / "sample catalog client.txt"
file.write_text("example")
_, data = pipe(["file-index-serve", "--index", "folders"], "find_files", dict(query="sample catalog"))
assert data["structuredContent"]["results"][0]["path"] == str(file)
file.unlink()
base = original["tool_servers"]["web"]["args"][2]
_, data = pipe(["web-search-serve", "--searxng", base], "search", dict(query="sample catalog"))
assert data["structuredContent"]["results"][0]["title"] == "Example"

catalog, _ = pipe(["mcp-serve"], "current_time", {})
assert "error" in catalog
settings = json.loads(json.dumps(original))
settings["agent"]["serve_tools"] = True
settings["approval_policy"] = "changes"
settings = update(settings)
catalog, result = pipe(["mcp-serve"], "current_time", {})
assert any(tool["name"] == "current_time" for tool in catalog["result"]["tools"])
assert result["isError"] is False and result["content"][0]["text"]
_, result = pipe(["mcp-serve"], "set_volume", {"percent": 88})
assert result["isError"] and "approval" in result["content"][0]["text"]
with ThreadingHTTPServer(("127.0.0.1", 0), Tool) as http:
    http.calls = []
    threading.Thread(target=http.serve_forever, daemon=True).start()
    settings["tool_servers"]["fixture"] = dict(url="http://127.0.0.1:" + str(http.server_port),
        headers={"Authorization": "Bearer " + secret}, enabled=True, read_only=True,
        tools=["lookup"], approve_each_call=False)
    for on_demand, query in [(False, "Direct fixture"), (True, "App fixture")]:
        settings["tool_servers"]["fixture"]["on_demand"] = on_demand
        settings = update(settings)
        assert run("ask", "--model", "Demo", "--ephemeral", query).strip() == "Fixture match 123"
    settings["tool_servers"]["fixture"]["approve_each_call"] = True
    update(settings)
    assert "approval was withheld" in run("ask", "--model", "Demo", "--ephemeral", "App fixture")
    assert http.calls == [("/", "lookup")] * 2
    # These names in the reference inventory are generated from the two
    # configured server names. Check delivery, including both role bindings.
    settings = call("/settings")["settings"]
    for name, role in (("index", "file_search"), ("web", "web_search")):
        settings["tool_servers"][name] = dict(url=f"http://127.0.0.1:{http.server_port}/{name}",
            headers={"Authorization": "Bearer " + secret}, enabled=True, read_only=True,
            tools=["search"], approve_each_call=False)
        settings["roles"][role] = dict(server=name, tool="search", query_argument="q")
    update(settings)
    for name in ("index__search", "web__search"):
        assert run("ask", "--model", "Demo", "--ephemeral", name).strip() == "Fixture match 123"
    assert http.calls[2:] == [("/index", "search"), ("/web", "search")]
    http.shutdown()
original["_revision"] = call("/settings")["settings"]["_revision"]
update(original)
assert not call("/tools/catalog")["ok"]
print("PASS file, SearXNG, MCP stdio, lending, direct and on-demand tools, role aliases and refusal")
