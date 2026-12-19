//! Happy Bot's own SearXNG through the real routes: the setup choice, set-up
//! with a test search, the saved web role, a forced update to a new image
//! digest, and removal. Fake `docker` and `systemctl` programs record their
//! calls; `systemctl restart` launches a small loopback SearXNG stand-in on
//! the port the generated unit publishes. Nothing contacts the network or the
//! user's service manager.
use super::*;

const FAKE_SEARXNG: &str = r#"
import http.server, json, sys
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        body = b"OK" if self.path == "/healthz" else json.dumps({"results": [{"url": "https://example.org/weather", "title": "Weather", "content": "Sunny"}]}).encode()
        self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
"#;

fn fakes(root: &Path, digest: &str) {
    let bin = root.join("bin");
    let log = root.join("calls.log");
    let script = |name: &str, body: String| {
        let path = bin.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    };
    symlink("/usr/bin/python3", bin.join("python3")).unwrap();
    symlink("/bin/sh", bin.join("sh")).unwrap();
    for tool in ["sed", "grep", "kill", "cat"] {
        let _ = symlink(format!("/usr/bin/{tool}"), bin.join(tool));
    }
    fs::write(root.join("fake_searxng.py"), FAKE_SEARXNG).unwrap();
    script(
        "docker",
        format!(
            "#!/bin/sh\necho \"docker $*\" >> '{log}'\ncase \"$1 $2\" in\n  'image inspect') echo 'docker.io/searxng/searxng@{digest}' ;;\nesac\nexit 0\n",
            log = log.display()
        ),
    );
    script(
        "systemctl",
        format!(
            "#!/bin/sh\necho \"systemctl $*\" >> '{log}'\nif [ \"$2\" = restart ]; then\n  unit=\"$XDG_CONFIG_HOME/systemd/user/$3\"\n  port=$(sed -n 's/.*-p 127.0.0.1:\\([0-9]*\\):8080.*/\\1/p' \"$unit\")\n  [ -f '{root}/server.pid' ] && kill $(cat '{root}/server.pid') 2>/dev/null\n  python3 '{root}/fake_searxng.py' \"$port\" >/dev/null 2>&1 &\n  echo $! > '{root}/server.pid'\nfi\nexit 0\n",
            log = log.display(),
            root = root.display()
        ),
    );
}
/// Stops the stand-in server even when an assertion fails.
struct Fixture(std::path::PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Ok(pid) = fs::read_to_string(self.0.join("server.pid")) {
            let _ = Command::new("kill").arg(pid.trim()).status();
        }
    }
}

#[test]
fn set_up_update_and_remove_own_searxng() {
    let root = make_root();
    fakes(root.path(), "sha256:1111");
    let d = Daemon::start(root);
    // Dropped before the daemon, while its temporary root still exists.
    let _fixture = Fixture(d.root.path().to_path_buf());
    let choices = d.post("/search/choices", json!({"role":"web_search"}), 200);
    let mine = &choices["choices"][0];
    assert_eq!(mine["id"], "builtin:searxng", "{choices}");
    assert_eq!(mine["title"], "Set up SearXNG for me");
    assert_eq!(mine["ready"], true);
    assert_eq!(mine["inputs"][0]["name"], "SEARXNG_CONTACT");

    let bad = d.post(
        "/search/use",
        json!({"role":"web_search","choice":"builtin:searxng","inputs":{"SEARXNG_CONTACT":"not an address"}}),
        400,
    );
    assert_eq!(bad["ok"], false);

    let used = d.post(
        "/search/use",
        json!({"role":"web_search","choice":"builtin:searxng","inputs":{"SEARXNG_CONTACT":"me@example.org"}}),
        200,
    );
    assert_eq!(used["ok"], true, "{used}");
    let base = d.root.path();
    let state: Value = serde_json::from_slice(
        &fs::read(base.join("data/happy-bot/features/searxng/state.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(state["method"], "container");
    assert_eq!(state["contact"], "mailto:me@example.org");
    let port = state["port"].as_u64().unwrap();
    let settings =
        fs::read_to_string(base.join("data/happy-bot/features/searxng/config/settings.yml"))
            .unwrap();
    assert!(settings.contains("contact_url: \"mailto:me@example.org\""));
    let unit =
        fs::read_to_string(base.join("config/systemd/user/happy-bot-searxng.service")).unwrap();
    assert!(unit.contains(&format!("-p 127.0.0.1:{port}:8080")));
    let config: Value =
        serde_json::from_slice(&fs::read(base.join("config/happy-bot/config.json")).unwrap())
            .unwrap();
    assert_eq!(config["roles"]["web_search"]["server"], "searxng");
    assert_eq!(
        config["tool_servers"]["searxng"]["args"],
        json!([
            "web-search-serve",
            "--searxng",
            format!("http://127.0.0.1:{port}")
        ])
    );
    // The connected server now lists first, as in the reference.
    let again = d.post("/search/choices", json!({"role":"web_search"}), 200);
    let mine = again["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "builtin:searxng")
        .unwrap();
    assert_eq!(mine["title"], "Your SearXNG, set up by Happy Bot");
    assert_eq!(mine["inputs"][0]["value"], "me@example.org");

    let status = d.post("/searxng", json!({"action":"status"}), 200);
    assert_eq!(status["set_up"], true);
    assert_eq!(status["address"], format!("http://127.0.0.1:{port}"));

    // A forced update moves to the digest the engine resolves for :latest.
    fs::remove_file(base.join("bin/docker")).unwrap();
    fs::remove_file(base.join("bin/systemctl")).unwrap();
    fs::remove_file(base.join("bin/python3")).unwrap();
    fs::remove_file(base.join("bin/sh")).unwrap();
    for tool in ["sed", "grep", "kill", "cat"] {
        let _ = fs::remove_file(base.join("bin").join(tool));
    }
    fakes(base, "sha256:2222");
    let updated = d.post("/searxng", json!({"action":"update"}), 200);
    assert_eq!(updated["message"], "SearXNG was updated.", "{updated}");
    let unit =
        fs::read_to_string(base.join("config/systemd/user/happy-bot-searxng.service")).unwrap();
    assert!(unit.contains("searxng@sha256:2222"));
    let calls = fs::read_to_string(base.join("calls.log")).unwrap();
    assert!(calls.contains("docker pull docker.io/searxng/searxng:latest"));
    // Setup pins the reference digest; the superseded image is removed.
    assert!(calls.contains(
        "docker image rm docker.io/searxng/searxng@sha256:cf1291dbfb8f21585ebbaeb2665d5ecd10431c62cbbcf6503301f362a9c3f6db"
    ));

    let removed = d.post("/searxng", json!({"action":"remove"}), 200);
    assert_eq!(removed["message"], "Happy Bot's SearXNG was removed.");
    assert!(
        !base
            .join("config/systemd/user/happy-bot-searxng.service")
            .exists()
    );
    assert!(
        !base
            .join("data/happy-bot/features/searxng/state.json")
            .exists()
    );
    let calls = fs::read_to_string(base.join("calls.log")).unwrap();
    assert!(calls.contains("systemctl --user disable --now happy-bot-searxng.service"));
    assert!(calls.contains("docker rm -f happy-bot-searxng"));
    assert_eq!(
        d.post("/searxng", json!({"action":"status"}), 200)["set_up"],
        false
    );
}
