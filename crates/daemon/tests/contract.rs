//! Process-level tests of the Linux daemon's HTTP and discovery contracts.
//!
//! Each scenario launches an ephemeral subprocess with isolated HOME, PATH and XDG settings,
//! compares replies with Python fixtures, then drops the child and removes its temp directory.
//! Tests exercise host/origin/token rejection, byte counts, concurrent requests and preservation
//! of foreign discovery files. Unexpected errors fail the case. No test requires a model,
//! installed daemon or session-bus connection.
#![cfg(target_os = "linux")]
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

struct Daemon {
    child: Child,
    root: TempDir,
    state: Value,
    token: String,
}
fn command(root: &Path, port: &str) -> Command {
    let daemon = env!("CARGO_BIN_EXE_happy-bot-daemon");
    // A container or a private network namespace may run us as uid 0.
    // The desktop user cannot bypass modes on a read-only fixture.
    let mut cmd = if happy_bot_platform::uid() == 0 {
        let mut user = Command::new("/usr/bin/setpriv");
        // Some namespace launchers populate the inheritable and ambient
        // sets. Dropping the bounding bits alone can leave access intact.
        user.args([
            "--inh-caps=-all",
            "--ambient-caps=-all",
            "--bounding-set=-dac_override,-dac_read_search",
            "--",
            daemon,
        ]);
        user
    } else {
        Command::new(daemon)
    };
    cmd.env_clear()
        .current_dir(root)
        .env("PATH", root.join("bin"))
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/fixture-bus", root.display()),
        )
        .env("HOME", "/happy-bot-fixture/home")
        .env("LOGNAME", "test-user")
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .args(["--foreground", "--port", port]);
    cmd
}
impl Daemon {
    fn start(root: TempDir) -> Self {
        let cmd = command(root.path(), "0");
        Self::start_command(root, cmd)
    }
    fn start_command(root: TempDir, mut cmd: Command) -> Self {
        let mut child = cmd.spawn().unwrap();
        let runtime = root.path().join("runtime/happy-bot");
        let deadline = Instant::now() + Duration::from_secs(5);
        let state: Value = loop {
            if let Ok(bytes) = fs::read(runtime.join("daemon.json"))
                && let Ok(state) = serde_json::from_slice::<Value>(&bytes)
                && state["pid"] == child.id()
            {
                break state;
            }
            assert!(
                child.try_wait().unwrap().is_none(),
                "daemon exited during startup"
            );
            assert!(Instant::now() < deadline, "startup timeout");
            thread::sleep(Duration::from_millis(10));
        };
        let token = fs::read_to_string(runtime.join("token")).unwrap();
        Self {
            child,
            root,
            state,
            token,
        }
    }
    fn addr(&self) -> &str {
        self.state["base_url"]
            .as_str()
            .unwrap()
            .strip_prefix("http://")
            .unwrap()
    }
    fn get(&self, path: &str) -> Value {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(4)))
            .build()
            .into();
        let mut r = agent
            .get(format!("http://{}{path}", self.addr()))
            .header("Authorization", format!("Bearer {}", self.token))
            .call()
            .unwrap();
        assert_eq!(
            r.headers()["content-type"],
            "application/json; charset=utf-8"
        );
        assert_eq!(r.headers()["cache-control"], "no-store");
        let size: usize = r.headers()["content-length"]
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        let body = r.body_mut().read_to_vec().unwrap();
        assert_eq!(body.len(), size);
        serde_json::from_slice(&body).unwrap()
    }
    fn post(&self, path: &str, payload: Value, expected: u16) -> Value {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(4)))
            .build()
            .into();
        let mut result = agent
            .post(format!("http://{}{path}", self.addr()))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .send(payload.to_string())
            .unwrap();
        let status = result.status().as_u16();
        let body: Value =
            serde_json::from_slice(&result.body_mut().read_to_vec().unwrap()).unwrap();
        assert_eq!(status, expected, "{body}");
        body
    }
    fn raw(&self, method: &str, path: &str, host: &str, extra: &str) -> (u16, Value) {
        let mut s = TcpStream::connect(self.addr()).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: {host}\r\n{extra}Connection: close\r\n\r\n"
        )
        .unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).unwrap();
        let (head, body) = reply.split_once("\r\n\r\n").unwrap();
        (
            head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            serde_json::from_str(body).unwrap(),
        )
    }
    fn stop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            nix::sys::signal::kill(
                nix::unistd::Pid::from_raw(self.child.id() as i32),
                nix::sys::signal::Signal::SIGTERM,
            )
            .unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                if let Some(status) = self.child.try_wait().unwrap() {
                    assert!(status.success());
                    break;
                }
                assert!(Instant::now() < deadline, "shutdown stalled");
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
/// The next connection to a mock model that is not the daemon's busy probe
/// (`GET /slots`), which is answered 404 like a server without slots.
fn model_connection(listener: &std::net::TcpListener, limit: Duration) -> std::net::TcpStream {
    use std::io::Write as _;
    listener.set_nonblocking(true).unwrap();
    let start = Instant::now();
    loop {
        if let Ok((mut stream, _)) = listener.accept() {
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut head = [0u8; 10];
            for _ in 0..200 {
                if stream.peek(&mut head).is_ok_and(|n| n >= head.len()) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            if &head == b"GET /slots" {
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            }
            return stream;
        }
        assert!(start.elapsed() < limit, "no model request");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn make_root() -> TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("config/happy-bot")).unwrap();
    fs::create_dir_all(root.path().join("data/happy-bot")).unwrap();
    let bin = root.path().join("bin");
    fs::create_dir(&bin).unwrap();
    for name in ["konsole", "kwi", "xterm"] {
        let exe = bin.join(name);
        fs::write(&exe, []).unwrap();
        fs::set_permissions(exe, fs::Permissions::from_mode(0o700)).unwrap();
    }
    root
}
fn compare(actual: &Value, expected: &Value, path: &str) {
    if let (Some(a), Some(e)) = (actual.as_object(), expected.as_object()) {
        assert_eq!(
            a.keys().collect::<Vec<_>>(),
            e.keys().collect::<Vec<_>>(),
            "{path}"
        );
        for (k, v) in e {
            compare(&a[k], v, &format!("{path}/{k}"));
        }
    } else {
        assert_eq!(actual, expected, "{path}");
    }
}
fn golden(name: &str, fixture: &str, clean: bool) {
    let reference: Value =
        serde_json::from_str(include_str!("../../../tests/reference/python.json")).unwrap();
    let f: Value = if clean {
        reference[name].clone()
    } else {
        serde_json::from_str(fixture).unwrap()
    };
    golden_case(name, &f, &reference[name], clean);
}

fn golden_case(name: &str, f: &Value, reference: &Value, clean: bool) {
    let root = make_root();
    let config = root.path().join("config/happy-bot/config.json");
    if !f["config"].is_null() {
        fs::write(&config, f["config"].to_string()).unwrap()
    }
    let original = fs::read(&config).ok();
    let month = happy_bot_platform::local_month().unwrap();
    fs::write(
        root.path().join("data/happy-bot/spend.json"),
        json!({month.trim():{"local":{"cost":1.0}}}).to_string(),
    )
    .unwrap();
    fs::write(
        root.path().join("config/user-dirs.dirs"),
        "XDG_DOWNLOAD_DIR=\"$HOME/Incoming\"\n",
    )
    .unwrap();
    let d = Daemon::start(root);
    if name == "invalid" {
        assert_recovery(&d, Some(f["health"]["settings_error"].as_str().unwrap()));
        assert_eq!(fs::read(&config).ok(), original);
        return;
    }
    let mut expected = f["settings"].clone();
    for key in ["effective_folders", "terminals"] {
        expected[key] = reference["settings"][key].clone();
    }
    let mut result = d.get("/settings");
    let revision = result["settings"]
        .as_object_mut()
        .unwrap()
        .remove("_revision")
        .unwrap();
    assert_eq!(revision.as_str().unwrap().len(), 64);
    if clean {
        assert_eq!(
            result["settings"]
                .as_object_mut()
                .unwrap()
                .remove("skynet_mode"),
            Some(json!(false))
        );
    }
    compare(&result, &expected, "/settings");
    assert!(!result.to_string().contains("synthetic-secret"));
    let mut health = d.get("/health?from=panel");
    assert_eq!(health["pid"], d.child.id());
    let source = health.as_object_mut().unwrap().remove("settings_source");
    assert_eq!(
        health.as_object_mut().unwrap().remove("active_turns"),
        Some(json!(0))
    );
    // No phone is paired before the person pairs one.
    assert_eq!(
        health.as_object_mut().unwrap().remove("phones"),
        Some(json!(false))
    );
    assert!(
        health
            .as_object_mut()
            .unwrap()
            .remove("pending_work")
            .unwrap()
            .is_boolean()
    );
    let services = health.as_object_mut().unwrap().remove("services").unwrap();
    for key in ["file_search", "web_search"] {
        assert_eq!(services[key]["configured"], health["setup"][key]);
        assert_eq!(services[key]["checked"], false);
    }
    assert_eq!(health["uid"], happy_bot_platform::uid());
    assert_eq!(health["base_url"], d.state["base_url"]);
    for key in ["pid", "uid", "base_url"] {
        health[key] = json!(format!("${key}"));
    }
    let mut expected = reference["health"].clone();
    if clean {
        assert_eq!(
            health.as_object_mut().unwrap().remove("skynet"),
            Some(json!(false))
        );
    } else {
        expected
            .as_object_mut()
            .unwrap()
            .extend(f["health"].as_object().unwrap().clone());
    }
    compare(&health, &expected, "/health");
    assert_eq!(
        source,
        Some(json!(if original.is_some() {
            "file"
        } else {
            "defaults"
        }))
    );
    assert_eq!(d.state["pid"], d.child.id());
    assert_eq!(d.state["schema"], "happy_bot_daemon.v1");
    assert_eq!(d.state["status"], "idle");
    assert_eq!(d.state["user"], "test-user");
    assert_eq!(fs::read(config).ok(), original);
}
#[test]
fn missing_empty_and_old_partial_settings_share_the_same_defaults() {
    let root = make_root();
    let home = root.path();
    let path = home.join("absent.json");
    let missing = happy_bot_core::Settings::load(&path, home).unwrap();
    assert!(!path.exists());
    let mut expected = json!(missing.value);
    assert!(expected.get("model_order").is_none());
    assert_eq!(expected, happy_bot_core::defaults());
    expected["model_order"] = json!([]);
    for profile in [json!({}), json!({"version":1, "agent":{}, "ui":{}})] {
        let settings =
            happy_bot_core::Settings::parse(profile.to_string().as_bytes(), home).unwrap();
        compare(&json!(settings.value), &expected, "/settings");
    }
    let old = br#"{"version":1, "agent":{"max_steps":12, "remembered_facts":["hello"]}}"#;
    let settings = happy_bot_core::Settings::parse(old, home).unwrap();
    expected["agent"]["max_steps"] = json!(12);
    expected["agent"]["remembered_facts"] = json!([{"text":"hello","prompt":"","local_only":true}]);
    compare(&json!(settings.value), &expected, "/legacy");
}

#[test]
fn missing_config() {
    golden("missing", include_str!("fixtures/missing.json"), false)
}
#[test]
fn populated_and_redacted() {
    golden("current", include_str!("fixtures/current.json"), false)
}
#[test]
fn legacy_config() {
    golden("legacy", include_str!("fixtures/legacy.json"), false)
}
#[test]
fn unsupported_config() {
    golden("invalid", include_str!("fixtures/invalid.json"), false)
}
#[test]
fn malformed_config() {
    let root = make_root();
    let config = root.path().join("config/happy-bot/config.json");
    fs::write(&config, "[").unwrap();
    let d = Daemon::start(root);
    assert!(
        d.get("/health")["settings_error"]
            .as_str()
            .unwrap()
            .starts_with("could not read ")
    );
    assert_recovery(&d, None);
    assert_eq!(fs::read(config).unwrap(), b"[");
}
#[test]
fn authorization_and_routes() {
    let d = Daemon::start(make_root());
    let auth = format!("Authorization: Bearer {}\r\n", d.token);
    for (method, path, host, extra, status, message) in [
        ("GET", "/health", "elsewhere", "", 403, "forbidden host"),
        (
            "GET",
            "/health",
            d.addr(),
            "Origin: null\r\n",
            403,
            "browser requests are not allowed",
        ),
        (
            "OPTIONS",
            "/health",
            "elsewhere",
            "",
            403,
            "browser requests are not allowed",
        ),
        (
            "GET",
            "/settings",
            d.addr(),
            "",
            401,
            "missing or invalid token",
        ),
        (
            "GET",
            "/health",
            d.addr(),
            "Authorization: Bearer wrong\r\n",
            401,
            "missing or invalid token",
        ),
        ("GET", "/status", d.addr(), &auth, 404, "unknown endpoint"),
        (
            "PUT",
            "/settings",
            d.addr(),
            &auth,
            400,
            "A JSON object is required.",
        ),
    ] {
        assert_eq!(
            d.raw(method, path, host, extra),
            (
                status,
                if status == 400 {
                    json!({"ok":false,"code":"invalid","error":message})
                } else {
                    json!({"ok":false,"error":message})
                }
            )
        );
    }
    assert_eq!(
        d.raw(
            "GET",
            "/health",
            &d.addr().replace("127.0.0.1", "localhost"),
            &auth
        )
        .0,
        200
    );
}
#[test]
fn runtime_lifecycle() {
    let mut d = Daemon::start(make_root());
    let dir = d.root.path().join("runtime/happy-bot");
    for (path, mode) in [
        (dir.clone(), 0o700),
        (dir.join("token"), 0o600),
        (dir.join("daemon.json"), 0o600),
    ] {
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, mode);
    }
    for port in [d.addr().split(':').nth(1).unwrap(), "0"] {
        assert!(
            !command(d.root.path(), port)
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(fs::read_to_string(dir.join("token")).unwrap(), d.token);
    }
    let first = d.token.clone();
    assert_eq!(first.len(), 43);
    assert!(
        first
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    );
    d.stop();
    assert!(!dir.join("token").exists());
    assert!(!dir.join("daemon.json").exists());
    let root = std::mem::replace(&mut d.root, make_root());
    let next = Daemon::start(root);
    assert_ne!(first, next.token);
}
#[test]
fn unsafe_runtime_and_bind() {
    let root = make_root();
    let dir = root.path().join("runtime");
    fs::create_dir(&dir).unwrap();
    symlink(root.path().join("config"), dir.join("happy-bot")).unwrap();
    assert!(
        !command(root.path(), "0")
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
    assert!(!root.path().join("config/token").exists());
    assert!(
        !command(root.path(), "0")
            .args(["--host", "0.0.0.0"])
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn custom_storage_and_appearance() {
    golden("custom", include_str!("fixtures/custom.json"), false)
}
#[test]
fn invalid_field_diagnostics() {
    let root = make_root();
    let path = root.path().join("config/happy-bot/config.json");
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/invalid_fields.json")).unwrap();
    for case in cases {
        fs::write(&path, case["config"].to_string()).unwrap();
        let settings = happy_bot_core::Settings::load(&path, root.path());
        assert_eq!(
            settings.err().unwrap(),
            case["message"],
            "{}",
            case["config"]
        );
    }
}

#[test]
fn large_settings_keep_content_length() {
    let root = make_root();
    let facts: Vec<_> = (0..90)
        .map(|n| format!("{n} {}", "x".repeat(400)))
        .collect();
    let config = json!({"agent":{"remembered_facts":facts}});
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let d = Daemon::start(root);
    let body = d.get("/settings");
    assert_eq!(
        body["settings"]["agent"]["remembered_facts"]
            .as_array()
            .unwrap()
            .len(),
        90
    );
}

fn mark_private(directory: &Path) {
    for name in ["token", "daemon.json"] {
        fs::set_permissions(directory.join(name), fs::Permissions::from_mode(0o600)).unwrap();
    }
}
#[test]
fn foreign_live_owner_is_probed_and_preserved() {
    let root = make_root();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let state=json!({"pid":std::process::id(),"base_url":format!("http://{}",listener.local_addr().unwrap())}).to_string();
    let dir = root.path().join("runtime/happy-bot");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("token"), "foreign").unwrap();
    fs::write(dir.join("daemon.json"), &state).unwrap();
    mark_private(&dir);
    let responder = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 1024];
        let n = stream.read(&mut request).unwrap();
        assert!(request[..n].starts_with(b"GET /health "));
        stream
            .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
    });
    assert!(
        !command(root.path(), "0")
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
    responder.join().unwrap();
    assert_eq!(fs::read_to_string(dir.join("daemon.json")).unwrap(), state);
    assert_eq!(fs::read_to_string(dir.join("token")).unwrap(), "foreign");
}
#[test]
fn cleanup_preserves_replaced_and_modified_files() {
    let mut daemon = Daemon::start(make_root());
    let dir = daemon.root.path().join("runtime/happy-bot");
    let replacement = dir.join("replacement");
    fs::write(&replacement, &daemon.token).unwrap();
    fs::rename(replacement, dir.join("token")).unwrap();
    fs::write(dir.join("daemon.json"), "other state").unwrap();
    daemon.stop();
    assert_eq!(fs::read_to_string(dir.join("token")).unwrap(), daemon.token);
    assert_eq!(
        fs::read_to_string(dir.join("daemon.json")).unwrap(),
        "other state"
    );
}

#[test]
fn clean_python_reference() {
    for name in ["missing", "current", "custom", "legacy", "invalid"] {
        golden(name, "", true);
    }
}

#[test]
fn arbitrary_tool_arguments_roundtrip_without_type_coercion() {
    let root = make_root();
    let path = root.path().join("config/happy-bot/config.json");
    let args = json!({"extra":{"items":[true,null,0,1.5,{"foo":"007"}]}});
    let config = json!({"tool_servers":{"disk":{"command":"example"}},"roles":{"file_search":{"server":"disk","tool":"find","arguments":args}}});
    fs::write(path, config.to_string()).unwrap();
    let daemon = Daemon::start(root);
    assert_eq!(
        daemon.get("/settings")["settings"]["roles"]["file_search"]["arguments"],
        args
    );
}

#[test]
fn token_without_state_is_preserved() {
    let root = make_root();
    let dir = root.path().join("runtime/happy-bot");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("token"), "unidentified").unwrap();
    assert!(
        !command(root.path(), "0")
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(fs::read(dir.join("token")).unwrap(), b"unidentified");
    assert!(!dir.join("daemon.json").exists());
}
#[test]
fn stale_exited_owner_can_be_replaced() {
    let root = make_root();
    let dir = root.path().join("runtime/happy-bot");
    fs::create_dir_all(&dir).unwrap();
    // A reaped child supplies an actual stale PID.
    let mut old = command(root.path(), "invalid")
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = old.id();
    old.wait().unwrap();
    fs::write(dir.join("token"), "stale").unwrap();
    fs::write(
        dir.join("daemon.json"),
        json!({"pid":pid,"base_url":"http://127.0.0.1:1"}).to_string(),
    )
    .unwrap();
    mark_private(&dir);
    let daemon = Daemon::start(root);
    assert_ne!(daemon.token, "stale");
}

#[test]
fn kde_reference_including_migrations() {
    let cases: Value =
        serde_json::from_str(include_str!("../../../tests/reference/python-kde.json")).unwrap();
    for (name, f) in cases.as_object().unwrap() {
        golden_case(name, f, f, false);
    }
}

fn assert_recovery(d: &Daemon, reason: Option<&str>) {
    let health = d.get("/health");
    assert_eq!(health["status"], "recovery");
    assert_eq!(health["settings_source"], "invalid");
    assert!(health["models"].is_null());
    assert!(health["setup"].is_null());
    let message = health["settings_error"].as_str().unwrap();
    assert!(!message.is_empty());
    if let Some(reason) = reason {
        assert_eq!(message, reason);
    }
    let auth = format!("Authorization: Bearer {}\r\n", d.token);
    for (method, path) in [
        ("GET", "/settings"),
        ("GET", "/search?q=file"),
        ("GET", "/quick"),
        ("GET", "/quick/recent"),
        ("POST", "/quick/activate"),
        ("POST", "/open"),
    ] {
        let (status, body) = d.raw(method, path, d.addr(), &auth);
        assert_eq!(status, 503, "{path}");
        assert_eq!(body["ok"], false);
        assert!(body.get("settings").is_none());
        assert_eq!(body["code"], "invalid_settings");
        assert_eq!(body["error"], message);
    }
}

#[test]
fn rejected_credentials_never_echo_values_or_unlock_actions() {
    const SECRET: u64 = 7543526789;
    let model = json!({"provider":"openai_compatible","base_url":"https://example.invalid/v1","model":"demo"});
    for (key, config) in [
        ("api_key", json!({"models":{"test":{ "api_key":SECRET }}})),
        (
            "headers",
            json!({"models":{"test":{"headers":{"Demo":SECRET}}}}),
        ),
        (
            "headers",
            json!({"tool_servers":{"demo":{"command":"index","headers":{"Example":SECRET}}}}),
        ),
        (
            "env",
            json!({"tool_servers":{"demo":{"command":"index","env":{"Example":SECRET}}}}),
        ),
        ("api_key", json!({"voice":{"api_key":SECRET}})),
        ("api_key", json!({"pictures":{"api_key":SECRET}})),
        ("api_key", json!({"photos":{"api_key":SECRET}})),
        ("password", json!({"pim":{"dav":{"password":SECRET}}})),
        ("password", json!({"pim":{"mail":{"password":SECRET}}})),
        ("token", json!({"home":{"token":SECRET}})),
    ] {
        let mut input = config;
        if let Some(m) = input.pointer_mut("/models/test") {
            m.as_object_mut()
                .unwrap()
                .extend(model.as_object().unwrap().clone());
        }
        let root = make_root();
        let path = root.path().join("config/happy-bot/config.json");
        let bytes = input.to_string();
        fs::write(&path, &bytes).unwrap();
        let d = Daemon::start(root);
        let health = d.get("/health");
        assert!(!health.to_string().contains(&SECRET.to_string()));
        assert!(health["settings_error"].as_str().unwrap().contains(key));
        assert_recovery(&d, None);
        assert_eq!(fs::read_to_string(&path).unwrap(), bytes);
    }
}

fn accounting_home() -> TempDir {
    let root = make_root();
    let mut model = json!({"provider":"openai_compatible","base_url":"https://example.invalid/v1",
        "model":"demo","input_price":1,"monthly_cap":1});
    let mut models = json!({"paid":model,"other":model});
    model["monthly_cap"] = json!(0);
    models["uncapped"] = model;
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        json!({"models":models}).to_string(),
    )
    .unwrap();
    root
}
fn picker<'a>(health: &'a Value, name: &str) -> &'a Value {
    health["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap()
}

#[test]
fn accounting_is_per_model_and_prefers_original_store() {
    let root = accounting_home();
    let data = root.path().join("data/happy-bot");
    let original = data.join("spend.json");
    let other = root.path().join("relocated");
    fs::create_dir(&other).unwrap();
    fs::create_dir(data.join(".feature-files")).unwrap();
    symlink(&other, data.join(".feature-files/accounting")).unwrap();
    let daemon = Daemon::start(root);
    let month = happy_bot_platform::local_month().unwrap();
    let first = daemon.get("/health");
    assert!(picker(&first, "paid").get("unavailable").is_none());
    let ledger = json!({"1999-01":{"stale":{"cost":"oops"}}, &month:{
        "paid":{"cost":2.0},"other":{"cost":"oops"},"unrelated":null}})
    .to_string();
    fs::write(other.join("spend.json"), &ledger).unwrap();
    let health = daemon.get("/health");
    assert_eq!(picker(&health, "paid")["unavailable"], true);
    assert!(picker(&health, "paid").get("accounting_unknown").is_none());
    assert_eq!(picker(&health, "other")["accounting_unknown"], true);
    assert_eq!(picker(&health, "other")["unavailable"], true);
    assert!(picker(&health, "uncapped").get("unavailable").is_none());
    assert!(health["accounting_error"].is_string());
    fs::write(&original, json!({month:{"paid":{"cost":0.5}}}).to_string()).unwrap();
    let health = daemon.get("/health");
    assert!(picker(&health, "paid").get("unavailable").is_none());
    assert!(health.get("accounting_error").is_none());
    for damaged in ["{", "[]", r#"{"a":"old"} garbage"#] {
        fs::write(&original, damaged).unwrap();
        let health = daemon.get("/health");
        assert_eq!(picker(&health, "paid")["accounting_unknown"], true);
        assert_eq!(fs::read_to_string(&original).unwrap(), damaged);
    }
    assert_eq!(
        fs::read_to_string(other.join("spend.json")).unwrap(),
        ledger
    );
}

fn pipe(path: &Path) {
    nix::unistd::mkfifo(
        path,
        nix::sys::stat::Mode::S_IRUSR | nix::sys::stat::Mode::S_IWUSR,
    )
    .unwrap();
}

#[test]
fn pipes_cannot_stall_reads_shutdown_or_restart() {
    for capped in [false, true] {
        let root = if capped {
            accounting_home()
        } else {
            make_root()
        };
        let ledger = root.path().join("data/happy-bot/spend.json");
        let runtime = root.path().join("runtime/happy-bot");
        pipe(&ledger);
        pipe(&root.path().join("config/user-dirs.dirs"));
        let mut daemon = Daemon::start(root);
        let health = daemon.get("/health");
        assert_eq!(health["accounting_error"].is_string(), capped);
        assert_eq!(daemon.get("/settings")["ok"], true);
        daemon.stop();
        assert!(!runtime.join("daemon.json").exists());
        assert!(!runtime.join("token").exists());
        fs::remove_file(&ledger).unwrap();
        let next = Daemon::start(std::mem::replace(&mut daemon.root, make_root()));
        assert!(next.get("/health").get("accounting_error").is_none());
    }
}

#[test]
fn nonregular_oversized_or_dangling_config_requires_recovery() {
    for kind in ["pipe", "oversized", "dangling"] {
        let root = make_root();
        let file = root.path().join("config/happy-bot/config.json");
        match kind {
            "pipe" => pipe(&file),
            "oversized" => fs::File::create(&file)
                .unwrap()
                .set_len(8 * 1024 * 1024 + 1)
                .unwrap(),
            _ => symlink(root.path().join("absent"), &file).unwrap(),
        }
        let mut daemon = Daemon::start(root);
        assert_recovery(&daemon, None);
        daemon.stop();
        fs::remove_file(&file).unwrap();
        fs::write(&file, r#"{"history_days":0}"#).unwrap();
        let next = Daemon::start(std::mem::replace(&mut daemon.root, make_root()));
        assert_eq!(next.get("/settings")["settings"]["history_days"], 0);
    }
}

fn folder_daemon(retention: u32) -> Daemon {
    let root = make_root();
    let home = root.path().join("home");
    fs::create_dir_all(home.join("Documents")).unwrap();
    let apps = root.path().join("data/applications");
    fs::create_dir_all(&apps).unwrap();
    for (file, name, extra) in [
        ("catalog", "Tax Catalog", ""),
        ("hidden", "Tax Hidden", "Hidden=true"),
        ("kcm_demo", "Tax Page", "NoDisplay=true"),
    ] {
        fs::write(
            apps.join(format!("{file}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={name}\nExec=example\n{extra}\n"),
        )
        .unwrap();
    }
    for program in ["xdg-open", "gio", "systemsettings"] {
        let exe = root.path().join("bin").join(program);
        fs::write(
            &exe,
            "#!/bin/sh\nprintf '%s\\n' \"$#\" \"$@\" >> \"$HOME/opened\"\n",
        )
        .unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let config = json!({
        "history_days":retention,
        "tool_servers":{"disk":{"command":"/unused/happy-bot","args":["file-index-serve","--index","folders"],"read_only":true}},
        "roles":{"file_search":{"server":"disk","tool":"find_files"}}
    });
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let mut cmd = command(root.path(), "0");
    cmd.env("HOME", home)
        .env("XDG_DATA_DIRS", root.path().join("empty"));
    Daemon::start_command(root, cmd)
}

#[test]
fn searches_opens_and_rechecks_the_exact_file() {
    let daemon = folder_daemon(1);
    let home = daemon.root.path().join("home");
    let first = home.join("Documents/Café tax return $(demo) '26.pdf");
    let second = home.join("Documents/Tax previous return.pdf");
    for item in [&first, &second, &home.join(".tax return.pdf")] {
        fs::write(item, "temporary test").unwrap();
    }
    let result = daemon.get("/search?q=tax%20return");
    assert_eq!(result["hits"].as_array().unwrap().len(), 2);
    let hit = &result["hits"][0];
    assert_eq!(hit["location"], first.to_string_lossy().as_ref());
    assert_eq!(hit["kind"], "file");
    assert!(!home.join("opened").exists());
    assert_eq!(
        daemon.get("/search?q=tax&limit=0")["hits"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(daemon.get("/search?q=missing")["hits"], json!([]));
    let selected = json!({"location":hit["location"],"id":hit["id"]});
    assert_eq!(daemon.post("/open", selected.clone(), 200)["ok"], true);
    assert_eq!(daemon.get("/quick/recent")["results"][0]["id"], hit["id"]);
    fs::rename(&second, &first).unwrap();
    daemon.post("/open", selected.clone(), 400);
    assert_eq!(daemon.get("/quick/recent")["results"], json!([]));
    fs::remove_file(&first).unwrap();
    daemon.post("/open", selected, 400);
    assert_eq!(
        fs::read_to_string(home.join("opened")).unwrap(),
        format!("1\n{}\n", first.display())
    );
}

#[test]
fn private_files_and_unregistered_actions_stay_closed() {
    let daemon = folder_daemon(0);
    let home = daemon.root.path().join("home");
    let private = daemon.root.path().join("config/happy-bot/config.json");
    let alias = home.join("alias");
    symlink(&private, &alias).unwrap();
    let hard = home.join("hard");
    fs::hard_link(&private, &hard).unwrap();
    let unlisted = home.join("bad.desktop");
    fs::write(
        &unlisted,
        "[Desktop Entry]\nType=Application\nExec=example\n",
    )
    .unwrap();
    for file in [
        private,
        alias,
        hard,
        unlisted.clone(),
        "/proc/self/status".into(),
        "/dev/null".into(),
        "https://example.invalid".into(),
        ".".into(),
    ] {
        daemon.post("/open", json!({"location":file}), 400);
    }
    for (kind, target) in [
        ("command", "arbitrary"),
        ("settings", "kcm_absent"),
        ("launch", unlisted.to_str().unwrap()),
        ("ask", "a question"),
        ("other", "x"),
    ] {
        daemon.post(
            "/quick/activate",
            json!({"action":{"type":kind,"target":target}}),
            400,
        );
    }
    assert!(!home.join("opened").exists());
    daemon.post("/open", json!({"location":home.join("Documents")}), 200);
    assert_eq!(daemon.get("/quick/recent")["results"], json!([]));
}

#[test]
fn quick_results_revalidate_registered_shortcuts() {
    let daemon = folder_daemon(1);
    let results = daemon.get("/quick?q=tax");
    let rows = results["results"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let launch = &rows[0]["action"];
    let settings = &rows[1]["action"];
    assert_eq!(launch["type"], "launch");
    assert_eq!(settings["type"], "settings");
    let command = daemon.get("/quick?q=open%20doc&scope=commands")["results"][0]["action"].clone();
    assert_eq!(command["type"], "command");
    for action in [launch, settings, &command] {
        daemon.post("/quick/activate", json!({"action":action}), 200);
    }
    fs::remove_file(launch["target"].as_str().unwrap()).unwrap();
    daemon.post("/quick/activate", json!({"action":launch}), 400);
    let root = daemon.root.path();
    assert_eq!(
        fs::read_to_string(root.join("home/opened")).unwrap(),
        format!(
            "2\nlaunch\n{}/data/applications/catalog.desktop\n1\nkcm_demo\n1\n{}/home/Documents\n",
            root.display(),
            root.display()
        )
    );
}

#[test]
fn empty_and_unconfigured_search_are_different() {
    let d = Daemon::start(make_root());
    assert_eq!(
        d.get("/search?q=%20"),
        json!({"ok":true,"query":"","hits":[]})
    );
    let auth = format!("Authorization: Bearer {}\r\n", d.token);
    for (url, expected) in [
        ("/search?q=test", 409),
        ("/search?q=demo&limit=NaN", 400),
        ("/quick?q=test&scope=other", 400),
    ] {
        assert_eq!(d.raw("GET", url, d.addr(), &auth).0, expected);
    }
}

#[test]
fn file_queries_and_nested_arguments_are_checked_before_contacting_the_index() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    for (query, extra) in [
        ("user%22name%5Csecret", json!({})),
        ("synthetic-token", json!({})),
        ("report", json!({"options":[{"term":"user\"name\\secret"}]})),
    ] {
        let root = make_root();
        let config = json!({
            "agent":{"local_only":true},
            "tool_servers":{
                "index":{"read_only":true,"url":format!("http://{}/mcp",listener.local_addr().unwrap()),
                         "headers":{"Authorization":"Bearer synthetic-token"}},
                "other":{"command":"unused","env":{"KEY":"user\"name\\secret"}}
            },
            "roles":{"file_search":{"server":"index","tool":"lookup","arguments":extra}}
        });
        fs::write(
            root.path().join("config/happy-bot/config.json"),
            config.to_string(),
        )
        .unwrap();
        let d = Daemon::start(root);
        let auth = format!("Authorization: Bearer {}\r\n", d.token);
        let (status, reply) = d.raw("GET", &format!("/search?q={query}"), d.addr(), &auth);
        assert_eq!(status, 403, "{reply}");
        assert_eq!(reply["code"], "private");
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}

impl Daemon {
    fn save(&self, doc: Value, status: u16) -> Value {
        let mut r = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .new_agent()
            .put(format!("http://{}/settings", self.addr()))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .send(json!({"settings":doc}).to_string())
            .unwrap();
        let bytes = r.body_mut().read_to_vec().unwrap();
        let data: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(r.status().as_u16(), status, "{data}");
        data
    }
}
#[test]
fn private_settings_round_trip_and_endpoint_change() {
    let root = make_root();
    let fixture: Value = serde_json::from_str(include_str!("fixtures/current.json")).unwrap();
    let path = root.path().join("config/happy-bot/config.json");
    fs::write(&path, fixture["config"].to_string()).unwrap();
    let d = Daemon::start(root);
    d.post("/ui", json!({"changes":{"robot_style":"nixie"}}), 200);
    assert_eq!(d.get("/health")["ui"]["robot_style"], "nixie");
    let raw = fs::read_to_string(&path).unwrap();
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(
        raw.matches("synthetic-secret").count(),
        fixture["config"]
            .to_string()
            .matches("synthetic-secret")
            .count()
    );
    let mut cfg = d.get("/settings")["settings"].take();
    assert!(!cfg.to_string().contains("synthetic-secret"));
    cfg["models"]["local"]["base_url"] = json!("https://elsewhere.invalid");
    cfg["tool_servers"]["files"]["args"] = json!(["other"]);
    cfg["pim"]["mail"]["smtp_host"] = json!("elsewhere.invalid");
    cfg["voice"]["base_url"] = json!("https://elsewhere.invalid");
    let after = d.save(cfg, 200);
    assert!(!after.to_string().contains("synthetic-secret"));
    let raw: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(raw["models"]["local"]["api_key"], "");
    assert_eq!(raw["models"]["local"]["headers"], json!({}));
    assert_eq!(raw["tool_servers"]["files"]["env"], json!({}));
    assert_eq!(raw["pim"]["mail"]["password"], "");
    assert_eq!(raw["pim"]["dav"]["password"], "synthetic-secret");
    assert_eq!(raw["voice"]["api_key"], "");
}
#[test]
fn stale_settings_are_refused_and_revisions_stay_out_of_files() {
    let d = Daemon::start(make_root());
    let mut first = d.get("/settings")["settings"].take();
    let mut second = first.clone();
    first["agent"]["max_steps"] = json!(100);
    second["agent"]["command_timeout_seconds"] = json!(300);
    let changed = d.save(first, 200);
    assert_eq!(d.save(second, 409)["code"], "stale");
    let mut latest = d.get("/settings")["settings"].take();
    assert_eq!(changed["settings"], latest);
    assert_eq!(latest["agent"]["max_steps"], 100);
    latest["agent"]["command_timeout_seconds"] = json!(300);
    d.save(latest, 200);
    let file = fs::read_to_string(d.root.path().join("config/happy-bot/config.json")).unwrap();
    assert!(!file.contains("_revision"));
    assert!(
        d.get("/export")["data"]["settings"]
            .get("_revision")
            .is_none()
    );
}

#[test]
fn unrelated_saves_never_roll_back_a_fact_add_edit_or_deletion() {
    let d = Daemon::start(make_root());
    let mut old = d.get("/settings")["settings"].take();
    let mut steps = 20;
    for change in [
        json!({"action":"add", "fact":"I like tea."}),
        json!({"action":"edit", "old":"I like tea.", "fact":"I like coffee."}),
        json!({"action":"delete", "old":"I like coffee."}),
    ] {
        d.post("/memory", change, 200);
        let facts = d.get("/memory")["facts"].take();
        old["agent"]["max_steps"] = json!(steps);
        steps += 10;
        old = d.save(old, 200)["settings"].take();
        assert_eq!(old["agent"]["remembered_facts"], facts);
        assert_eq!(d.get("/memory")["facts"], facts);
    }
    assert_eq!(old["agent"]["remembered_facts"], json!([]));
}

#[test]
fn external_edits_and_invalid_changes_preserve_saved_settings() {
    let d = Daemon::start(make_root());
    let path = d.root.path().join("config/happy-bot/config.json");
    d.post("/memory", json!({"action":"add","fact":"Use litres."}), 200);
    let fact = d.get("/memory")["facts"][0].clone();
    assert_eq!(fact["local_only"], true);
    d.post("/memory", json!({"action":"delete","old":fact}), 200);
    let original = fs::read(&path).unwrap();
    d.post("/ui", json!({"changes":{"robot_style":"missing"}}), 400);
    assert_eq!(original, fs::read(&path).unwrap());
    fs::write(&path, b"{\"history_days\":0}").unwrap();
    d.post("/ui", json!({"changes":{"robot_style":"pip"}}), 409);
    assert_eq!(fs::read(&path).unwrap(), br#"{"history_days":0}"#);
}

#[path = "contract/app_servers.rs"]
mod app_servers;
#[path = "contract/app_tools.rs"]
mod app_tools;
#[path = "contract/desktop.rs"]
mod desktop;
#[path = "contract/desktop_commands.rs"]
mod desktop_commands;
#[path = "contract/desktop_context.rs"]
mod desktop_context;
#[path = "contract/desktop_gui.rs"]
mod desktop_gui;
#[path = "contract/desktop_windows.rs"]
mod desktop_windows;
#[path = "contract/doctor.rs"]
mod doctor;
#[path = "contract/fakes.rs"]
mod fakes;
#[path = "contract/file_tools.rs"]
mod file_tools;
#[path = "contract/home.rs"]
mod home;
#[path = "contract/kiwix_fixture.rs"]
mod kiwix_fixture;
#[path = "contract/library.rs"]
mod library;
#[path = "contract/mail.rs"]
mod mail;
#[path = "contract/office.rs"]
mod office;
#[path = "contract/phone_access.rs"]
mod phone_access;
#[path = "contract/phone_always_on.rs"]
mod phone_always_on;
#[path = "contract/phone_calls.rs"]
mod phone_calls;
#[path = "contract/phone_carry.rs"]
mod phone_carry;
#[path = "contract/phone_chat.rs"]
mod phone_chat;
#[path = "contract/phone_computer.rs"]
mod phone_computer;
#[path = "contract/phone_everyday.rs"]
mod phone_everyday;
#[path = "contract/phone_fetch.rs"]
mod phone_fetch;
#[path = "contract/phone_files.rs"]
mod phone_files;
#[path = "contract/phone_finds.rs"]
mod phone_finds;
#[path = "contract/phone_fixture.rs"]
mod phone_fixture;
#[path = "contract/phone_handover.rs"]
mod phone_handover;
#[path = "contract/phone_once.rs"]
mod phone_once;
#[path = "contract/phone_relay.rs"]
mod phone_relay;
#[path = "contract/phone_tools.rs"]
mod phone_tools;
#[path = "../src/session/photos/samples.rs"]
mod photo_samples;
#[path = "contract/photos.rs"]
mod photos;
#[path = "contract/picture_billing.rs"]
mod picture_billing;
#[path = "contract/picture_fixture.rs"]
mod picture_fixture;
#[path = "contract/picture_updates.rs"]
mod picture_updates;
#[path = "contract/pictures.rs"]
mod pictures;
#[path = "contract/radicale.rs"]
mod radicale;
#[path = "contract/routines.rs"]
mod routines;
#[path = "contract/searxng.rs"]
mod searxng;
#[path = "contract/shell_tools.rs"]
mod shell_tools;
#[path = "contract/speech.rs"]
mod speech;
#[path = "contract/storage.rs"]
mod storage;
#[path = "contract/system_tools.rs"]
mod system_tools;
#[path = "contract/turns.rs"]
mod turns;
#[path = "contract/wallpapers.rs"]
mod wallpapers;
#[path = "../src/session/library/fixture.rs"]
mod zim_fixture;

#[test]
fn web_suggestions_are_opt_in_local_and_respect_clear_after_restart() {
    let mut d = folder_daemon(1);
    let root = d.root.path();
    let ff = root.join("home/.mozilla/firefox/test/places.sqlite");
    let ch = root.join("config/chromium/Default/Bookmarks");
    let db = root.join("data/kactivitymanagerd/resources/database");
    for f in [&ff, &ch, &db] {
        fs::create_dir_all(f.parent().unwrap()).unwrap();
    }
    fs::write(&ch,r#"{"roots":{"folder":{"children":[{"type":"url","url":"https://example.net/a","name":"Testweb mark"}]}}}"#).unwrap();
    rusqlite::Connection::open(&ff).unwrap().execute_batch("
        CREATE TABLE moz_places(id,url,title,visit_count,last_visit_date,hidden);
        CREATE TABLE moz_bookmarks(fk,title,type);
        CREATE TABLE moz_historyvisits(place_id,visit_date);
        INSERT INTO moz_places VALUES(1,'https://www.example.org/login?private','Testweb private',8,unixepoch()*1000000,0);
        INSERT INTO moz_places VALUES(2,'https://www.example.org/','Testweb home',1,unixepoch()*1000000,0);
        INSERT INTO moz_bookmarks VALUES(2,'Testweb bookmark',1);").unwrap();
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "
        CREATE TABLE ResourceScoreCache(targettedResource,lastUpdate);
        CREATE TABLE ResourceInfo(targettedResource,title);
        INSERT INTO ResourceScoreCache VALUES('https://demo.test/recent',unixepoch());",
        )
        .unwrap();
    let before = fs::read(&ff).unwrap();
    let lookup = |d: &Daemon| d.get("/quick?q=testweb")["results"].clone();
    assert_eq!(lookup(&d), json!([]));
    assert_eq!(d.get("/quick/recent")["results"], json!([]));
    assert_eq!(d.get("/web/start")["sites"], json!([]));
    d.post(
        "/ui",
        json!({"changes":{"search_history":true,"search_bookmarks":true}}),
        200,
    );
    let hits = lookup(&d);
    assert_eq!(hits.as_array().unwrap().len(), 3, "{hits}");
    assert_eq!(hits[2]["action"]["type"], "visited");
    let sites = d.get("/web/start");
    assert_eq!(sites["sites"][0]["title"], "Testweb home");
    assert_eq!(sites["sites"][0]["location"], "https://www.example.org/");
    assert!(!sites.to_string().contains("private"));
    let visitor = d.get("/quick/recent")["results"][0].clone();
    assert_eq!(visitor["action"]["type"], "visited");
    for target in [&visitor["action"]["target"], &hits[2]["action"]["target"]] {
        d.post(
            "/quick/recent/remove",
            json!({"kind":"website","target":target}),
            200,
        );
    }
    assert_eq!(d.get("/quick/recent")["results"], json!([]));
    assert_eq!(lookup(&d).as_array().unwrap().len(), 2);
    let pin = d.post(
        "/web/site",
        json!({"url":"https://example.net/path#secret","action":"pin"}),
        200,
    );
    assert_eq!(pin["sites"][0]["location"], "https://example.net/");
    d.post(
        "/web/site",
        json!({"url":"https://example.org/","action":"hide"}),
        200,
    );
    for text in ["test", "Hello world", "TEST", " hello    World "] {
        d.post(
            "/web/search/remember",
            json!({"query":text,"revision":0}),
            200,
        );
    }
    let v = d.get("/web/start");
    assert_eq!(v["searches"], json!(["hello World", "TEST"]));
    assert_eq!(v["sites"].as_array().unwrap().len(), 1);
    d.post("/history/clear", json!({"kind":"search"}), 200);
    d.post(
        "/web/search/remember",
        json!({"query":"late","revision":0}),
        200,
    );
    assert_eq!(fs::read(&ff).unwrap(), before);
    d.stop();
    let root = std::mem::replace(&mut d.root, tempfile::tempdir().unwrap());
    let mut cmd = command(root.path(), "0");
    cmd.env("HOME", root.path().join("home"));
    let d = Daemon::start_command(root, cmd);
    let v = d.get("/web/start");
    assert_eq!(v["searches"], json!([]));
    assert_eq!(v["sites"][0]["pinned"], true);
    assert_eq!(lookup(&d).as_array().unwrap().len(), 2);
    assert_eq!(d.get("/quick/recent")["results"], json!([]));
    assert_eq!(fs::read(&ff).unwrap(), before);
}
#[test]
fn web_opener_rejects_local_and_credential_urls() {
    let d = folder_daemon(0);
    for bad in [
        "file:///tmp/a",
        "https://example.test/@k\nrun",
        "https://username:pass@example.test",
        "data:text/html,aaa",
        "-h",
        "javascript:alert(1)",
        "http://example.test/\\a",
    ] {
        d.post("/open/web", json!({"location":bad}), 400);
    }
    let url = "https://example.test/results?q=hello&part=two#section";
    d.post("/open/web", json!({"location":url}), 200);
    assert_eq!(
        fs::read_to_string(d.root.path().join("home/opened")).unwrap(),
        format!("1\n{url}\n")
    );
    d.post("/web/search/remember", json!({"query":"off"}), 200);
    assert_eq!(d.get("/web/start")["searches"], json!([]));
}

const LEGACY_LOGIN: &str = "[Desktop Entry]\nType=Application\nName=Happy Bot\nExec=happy-bot app start\nIcon=io.github.dragonswithin.happybot.rust\nTerminal=false\nX-HappyBotRust=true\n";

#[test]
fn daemon_start_repairs_only_the_earlier_bare_name_login_entry() {
    for (before, repaired) in [
        (LEGACY_LOGIN, true),
        ("[Desktop Entry]\nExec=happy-bot app start\n", false),
    ] {
        let root = make_root();
        let path = root
            .path()
            .join("config/autostart/io.github.dragonswithin.happybot.rust.desktop");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, before).unwrap();
        let home = root.path().join("home");
        let mut cmd = command(root.path(), "0");
        cmd.env("HOME", &home);
        let d = Daemon::start_command(root, cmd);
        let after = fs::read_to_string(&path).unwrap();
        if repaired {
            let exec = format!(
                "\nExec={} app start\n",
                home.join(".local/bin/happy-bot").display()
            );
            assert!(after.contains(&exec), "{after}");
            assert_eq!(d.get("/app")["autostart"], true);
        } else {
            assert_eq!(after, before);
        }
    }
}

#[test]
fn desktop_activation_and_login_entry_preserve_ownership() {
    let d = folder_daemon(1);
    let path = d
        .root
        .path()
        .join("config/autostart/io.github.dragonswithin.happybot.rust.desktop");
    // systemd's autostart generator does not search ~/.local/bin, so the entry
    // names the installed launcher by absolute path.
    let exec = format!(
        "\nExec={} app start\n",
        d.root.path().join("home/.local/bin/happy-bot").display()
    );
    assert_eq!(d.get("/app")["autostart"], false);
    d.post("/app", json!({"autostart":true}), 200);
    assert!(fs::read_to_string(&path).unwrap().contains(&exec));
    d.post("/app", json!({"autostart":false}), 200);
    assert!(!path.exists());
    fs::write(&path, "foreign").unwrap();
    d.post("/app", json!({"autostart":true}), 409);
    d.post("/app", json!({"autostart":false}), 409);
    assert_eq!(fs::read_to_string(&path).unwrap(), "foreign");
    assert_eq!(d.get("/app/wait")["count"], 0);
    d.post("/app/show", json!({"action":"setup:photos"}), 200);
    let v = d.get("/app/wait?seen=0");
    assert_eq!(v["action"], "setup:photos");
    assert_eq!(v["count"], 1);
    d.post("/app/panel-press", json!({}), 200);
    assert_eq!(d.get("/app/wait?seen=1&panel_seen=0")["panel_presses"], 1);
    d.post("/app/show", json!({"action":"chat:a/../../b"}), 400);
    d.post("/panel", json!({"bar_width":61}), 400);
    d.post("/panel", json!({"search_bar":1}), 400);
    d.post("/shortcuts", json!({"shortcut":"Meta+H; run"}), 400);
    let icon = d.get("/icon/activity");
    d.post("/history/clear", json!({"kind":"conversations"}), 200);
    let new = d.get(&format!(
        "/icon/activity?seen={}",
        icon["revision"].as_str().unwrap()
    ));
    assert_ne!(new["conversation_clear_revision"], "");
    assert_ne!(icon["revision"], new["revision"]);
}
