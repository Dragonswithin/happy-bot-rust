"""Loopback-only model, speech-to-text, search and picture generator fixture for the real desktop bridge."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import time

# A 1x1 PNG, base64-encoded, for the picture generator fixture.
PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP438DwHwAGgAJ/EEwb4QAAAABJRU5ErkJggg=="


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        if self.path.startswith("/search?"):
            value = {"results": [{"title": "Example", "url": "https://example.invalid/result", "content": "Search match"}]}
        else:
            value = {"data": [{"id": "demo", "context_length": 32768}]}
        self.wfile.write(json.dumps(value).encode())

    def do_POST(self):
        raw = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path == "/v1/audio/transcriptions":
            assert b'filename="speech.wav"' in raw and b"RIFF" in raw
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"text": " Hello from the microphone "}')
            return
        body = json.loads(raw)
        if self.path == "/v1/images/generations":
            # tst_Pictures.qml uses this fixture as the user's own picture generator.
            data = {"data": [{"b64_json": PNG}]}
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(json.dumps(data).encode())
            return
        if self.path == "/api/show":
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'{"capabilities":["tools"]}')
            return
        assert self.path == "/v1/chat/completions", self.path
        if body.get("model") == "unavailable":
            self.send_error(503)
            return
        users = [m["content"] for m in body["messages"] if m["role"] == "user"]
        # The daemon ends each user message with when it was sent; match on the request itself.
        request = users[-1].split("\n\n[Local date and time of this request: ")[0]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def send(delta, reason=None):
            data = {"choices": [{"delta": delta, "finish_reason": reason}]}
            self.wfile.write(("data: " + json.dumps(data, ensure_ascii=False) + "\r\n\r\n").encode())
            self.wfile.flush()

        def tool(name, args):
            send({"tool_calls": [{"index": 0, "id": "call_1", "function": {"name": name, "arguments": json.dumps(args)}}]}, "tool_calls")

        try:
            if Path("eval-fixture").exists() and "Dry run:" in body["messages"][0]["content"]:
                if body["messages"][-1]["role"] == "tool":
                    send({"content": "The result is 42."}, "stop")
                elif request == "What time is it?":
                    tool("current_time", {})
                elif request.startswith("Find documents"):
                    tool("list_directory", {})  # Missing path. This must fail.
                else:
                    send({"content": "No tools."}, "stop")
            elif request == "Reply with the word Ready.":
                send({"content": "Ready"}, "stop")
            elif str(request).startswith("Call get_weather"):
                tool("get_weather", {"city": "Paris", "units": {"system": "metric"}})
            elif str(request).startswith("In one reply"):
                send({"tool_calls": [{"id": "w", "index": 0, "function": {"name": "get_weather", "arguments": "{}"}},
                                     {"id": "t", "index": 1, "function": {"name": "get_time", "arguments": "{}"}}]}, "tool_calls")
            elif request in ("index__search", "web__search"):
                previous = [m for m in body["messages"] if m["role"] == "tool"]
                names = {t["function"]["name"] for t in body["tools"]}
                assert {"index__search", "web__search"} <= names
                if previous:
                    send({"content": previous[-1]["content"]}, "stop")
                else:
                    tool(request, {"q": "demo"})
            elif request in ("Direct fixture", "App fixture"):
                previous = [m for m in body["messages"] if m["role"] == "tool"]
                names = {t["function"]["name"] for t in body["tools"]}
                if request == "App fixture" and not previous:
                    assert "list_app_tools" in names and "fixture__lookup" not in names
                    tool("list_app_tools", {"app": "fixture"})
                elif request == "App fixture" and len(previous) == 1:
                    assert "lookup" in previous[-1]["content"] and "hidden" not in previous[-1]["content"]
                    tool("use_app_tool", {"app": "fixture", "tool": "lookup", "arguments": {"q": "demo"}})
                elif not previous:
                    assert "fixture__lookup" in names and "fixture__hidden" not in names
                    tool("fixture__lookup", {"q": "demo"})
                else:
                    send({"content": previous[-1]["content"]}, "stop")
            elif request == "Tell me the report number.":
                send({"content": "4242"}, "stop")
            elif request == "Partial reply fixture":
                send({"content": "Only the first half"}, "length")
            elif request == "Save a preference" and body["messages"][-1]["role"] != "tool":
                tool("remember", {"fact": "I like mint tea"})
            elif request == "List two files":
                folder = Path(os.environ["HOME"]) / "Documents"
                send({"content": f"Here they are:\n\n- `{folder}/plain.txt`\n- `{folder}/Café 100% #1.txt`\n"}, "stop")
            elif request == "Offer choices":
                tool("ask_user", {"question": "Which color?", "choices": ["Teal", "Amber"]})
            else:
                send({"content": "First "})
                time.sleep(0.35)
                send({"content": "café ✓" if len(users) == 1 else "follow-up ✓"}, "stop")
            self.wfile.write(b"data: [DONE]\r\n\r\n")
        except (BrokenPipeError, ConnectionResetError):
            pass


if __name__ == "__main__":
    server = ThreadingHTTPServer(("127.0.0.1", 0), Model)
    base = "http://127.0.0.1:" + str(server.server_port)
    config = {"models": {"Demo": {"provider": "openai_compatible", "model": "demo", "base_url": base + "/v1", "context_window": 32768}},
              "ui": {"robot_style": "rivet", "first_run_skipped": True},
              "tool_servers": {"web": {"command": "happy-bot", "args": ["web-search-serve", "--searxng", base], "read_only": True},
                               "index": {"command": "happy-bot", "args": ["file-index-serve", "--index", "folders"], "read_only": True}},
              "roles": {"file_search": {"server": "index", "tool": "find_files"}, "web_search": {"server": "web", "tool": "search"}}}
    root = Path(os.environ['XDG_CONFIG_HOME']) / 'happy-bot'
    root.mkdir(parents=True, exist_ok=True)
    (root / 'new.json').write_text(json.dumps(config))
    (root / 'new.json').rename(root / 'config.json')
    server.serve_forever()
