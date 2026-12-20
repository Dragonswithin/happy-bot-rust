"""A real daemon with a private loopback Ollama fixture and user-service double."""
import hashlib
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import runpy
import subprocess
import threading
import time

Model = runpy.run_path(str(Path(__file__).with_name("model.py")))["Model"]
assert Path.home() == Path.cwd() / "home"
assert Path(os.environ["XDG_CONFIG_HOME"]) == Path.cwd() / "config"
unit = Path("config/systemd/user/happy-bot-local-chat.service")
location = Path("data/happy-bot/features/local-chat")
fixture = "qwen3:0.6b"
model_key = "qwen3-0.6b"
digest = hashlib.sha256(b"source").hexdigest()
blobs = location / "models/blobs"
manifest = location / "models/manifests/registry.ollama.ai/library/qwen3/0.6b"
binary = Path("bin/ollama").absolute()
ctl = Path("bin/systemctl")
commands = Path.home() / "systemctl.log"
pull = threading.Event()
finish = threading.Event()
deleted = []


def call(path, method="GET", **body):
    value = json.dumps(dict(operation="request", method=method, path=path, body=body))
    return json.loads(subprocess.run(["happy-bot", "ui-request"], input=value, text=True,
                                    check=True, capture_output=True, timeout=20).stdout)


def wait(path, state="done"):
    for _ in range(300):
        data = call(path)
        if data.get("state") != "working":
            assert data.get("state") == state, data
            return data
        time.sleep(0.04)
    raise AssertionError(data)


class Engine(Model):
    def output(self, value):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(value).encode())

    def do_GET(self):
        if self.path == "/api/version":
            return self.output(dict(version="0.test"))
        if self.path == "/api/ps":
            return self.output(dict(models=[]))
        if self.path == "/api/tags":
            return self.output(dict(models=[dict(name=fixture, size=12, digest=digest)]))
        if self.path == "/v1/models":
            return self.output(dict(data=[dict(id=fixture)]))
        self.send_error(404)

    def do_POST(self):
        if self.path.startswith("/v1/"):
            return super().do_POST()
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert body["model"] == fixture
        if self.path == "/api/pull":
            pull.set()
            finish.wait(10)
            try:
                self.output(dict(status="success"))
            except BrokenPipeError:
                pass
        elif self.path == "/api/show":
            self.output(dict(capabilities=["tools"], parameters="draft_num_predict 2"))
        elif self.path == "/api/generate":
            self.output(dict(eval_count=32, eval_duration=1000000,
                             prompt_eval_count=64, prompt_eval_duration=1000000))
        elif self.path == "/api/create":
            assert body["parameters"] == {"draft_num_predict": 0}
            self.output(dict(status="success"))
        else:
            self.send_error(404)

    def do_DELETE(self):
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert self.path == "/api/delete" and data == {"model": fixture}
        deleted.append(data)
        manifest.unlink()
        self.output({})


original = call("/settings")["settings"]
binary.write_text("#!/bin/sh\nexit 1\n")
binary.chmod(0o700)
ctl.write_text("""#!/bin/sh
echo "$*" >> "$HOME/systemctl.log"
case "$*" in
    *FragmentPath*) echo "$XDG_CONFIG_HOME/systemd/user/happy-bot-local-chat.service" ;;
    *ActiveState*) echo active ;;
    "--user daemon-reload"|"--user restart happy-bot-local-chat.service") ;;
    *) exit 1 ;;
esac
""")
ctl.chmod(0o700)
with ThreadingHTTPServer(("127.0.0.1", 0), Engine) as http:
    threading.Thread(target=http.serve_forever, daemon=True).start()
    unit.parent.mkdir(parents=True, exist_ok=True)
    unit.write_text(f"""[Unit]
X-HappyBot=yes
[Service]
Environment=OLLAMA_HOST=127.0.0.1:{http.server_port}
Environment=OLLAMA_NO_CLOUD=1
Environment=OLLAMA_MODELS={location.absolute()}/models
ExecStart="{binary}" serve
""")
    assert not call("/models/starter", "POST", model="bad/../path")["ok"]
    options = call("/setup/options")
    assert options["ok"] and options["ollama"] and not commands.exists(), options
    # A tiny test machine still exercises inventory even when no real starter fits.
    fits = any(item["model"] == fixture for item in options["fitting_models"])
    if fits:
        assert call("/models/starter", "POST", model=fixture)["state"] == "working"
        assert pull.wait(4)
        assert not call("/models/starter", "POST", model=fixture)["ok"]
        call("/models/starter/stop", "POST")
        wait("/models/starter", "failed")
        finish.set()
        assert call("/settings")["settings"]["model_order"] == original["model_order"]
    blobs.mkdir(parents=True)
    (blobs / f"sha256-{digest}").write_bytes(b"source")
    manifest.parent.mkdir(parents=True)
    layer = dict(mediaType="application/vnd.docker.distribution.manifest.v2+json", size=6,
                 digest=f"sha256:{digest}")
    manifest.write_text(json.dumps(dict(layers=[layer], config=layer)))
    before = call("/models/installed")["models"]
    row = next(v for v in before if v["source"] == "managed")
    assert row["size"] == 12 and row["digest"] != digest and not row["configured"]
    assert not commands.exists()
    settings = call("/settings")["settings"]
    settings["agent"]["local_only"] = True
    assert call("/settings", "PUT", settings=settings)["ok"]
    assert not call("/setup/options/refresh", "POST", force=True)["ok"]
    if fits:
        assert call("/models/starter", "POST", model=fixture)["state"] == "working"
        wait("/models/starter")
        wait("/models/local-engine/tune")
        info = call("/models/local-engine?name=" + model_key)
        assert info["ok"] and info["tuning_summary"] and not info["loaded"], info
        assert call("/models/local-engine", "POST", memory_saver=True)["ok"]
        assert call("/models/local-engine?name=" + model_key)["threads"] == info["threads"]
        assert call("/models/installed")["models"][0]["configured"]
    data = dict(source="managed", model=fixture, digest=digest)
    assert not call("/models/installed/delete", "POST", **data)["ok"] and not deleted
    data["digest"] = row["digest"]
    assert call("/models/installed/delete", "POST", **data)["ok"]
    assert deleted == [{"model": fixture}] and not manifest.exists()
    assert call("/settings")["settings"]["model_order"] == original["model_order"]
    http.shutdown()
original["_revision"] = call("/settings")["settings"]["_revision"]
assert call("/settings", "PUT", settings=original)["ok"]
for file in (binary, ctl, unit):
    file.unlink()
print("PASS model inventory, Local Only, verified deletion, starter/tuning exercised", fits)
