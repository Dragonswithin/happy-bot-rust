//! The promises the session daemon keeps on every system, checked from outside.
//!
//! Each scenario starts the real daemon with its own temporary home, talks to it
//! as the app does and ends it. Linux and Windows run the same scenarios. The
//! Linux desktop, tools and services are in `contract.rs`. The model is a small
//! server in the test itself; nothing leaves this computer.
use happy_bot_platform::{SessionDir, disk};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const SECRET: &str = "Secret-Model-Key";

/// Where the daemon keeps its files below the temporary home.
fn folder(root: &Path, name: &str) -> PathBuf {
    let linux = match name {
        "Settings" => "config/happy-bot",
        "Data" => "data/happy-bot",
        _ => "runtime/happy-bot",
    };
    if cfg!(windows) {
        root.join("Happy Bot").join(name)
    } else {
        root.join(linux)
    }
}
fn daemon(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_happy-bot-daemon"));
    command
        .args(["--foreground", "--port", "0"])
        .current_dir(root)
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("LOCALAPPDATA", root)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_RUNTIME_DIR", root.join("runtime"))
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/happy-bot-test/none")
        .env_remove("WAYLAND_DISPLAY");
    // No program of this computer may answer, least of all one that opens files.
    #[cfg(unix)]
    command.env("PATH", root.join("bin"));
    command
}
struct Daemon {
    child: Child,
    root: TempDir,
    address: String,
    token: String,
}
impl Daemon {
    fn start(root: TempDir, config: &Value) -> Self {
        let settings = folder(root.path(), "Settings");
        disk::private_dirs(&settings).unwrap();
        if !config.is_null() {
            fs::write(settings.join("config.json"), config.to_string()).unwrap();
        }
        #[cfg(unix)]
        disk::private_dirs(&root.path().join("runtime")).unwrap();
        Self::again(root)
    }
    /// Start with what an earlier daemon left behind.
    fn again(root: TempDir) -> Self {
        let mut child = daemon(root.path()).spawn().unwrap();
        let session = folder(root.path(), "Session");
        let deadline = Instant::now() + Duration::from_secs(20);
        let address = loop {
            if let Ok(bytes) = fs::read(session.join("daemon.json"))
                && let Ok(state) = serde_json::from_slice::<Value>(&bytes)
                && state["pid"] == child.id()
            {
                break state["base_url"].as_str().unwrap().replace("http://", "");
            }
            assert!(child.try_wait().unwrap().is_none(), "the daemon ended");
            assert!(Instant::now() < deadline, "the daemon did not start");
            sleep(Duration::from_millis(20));
        };
        let token = fs::read_to_string(session.join("token")).unwrap();
        Self {
            child,
            root,
            address,
            token,
        }
    }
    fn send(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let request = ureq::http::Request::builder()
            .method(method)
            .uri(format!("http://{}{path}", self.address))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .unwrap();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .allow_non_standard_methods(true)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        let mut reply = agent.run(request).unwrap();
        let bytes = reply.body_mut().read_to_vec().unwrap();
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (reply.status().as_u16(), value)
    }
    fn get(&self, path: &str) -> Value {
        let (status, value) = self.send("GET", path, &Value::Null);
        assert_eq!(status, 200, "{path} {value}");
        value
    }
    /// Ask it to end, and give back its home.
    fn stop(mut self) -> TempDir {
        #[cfg(unix)]
        nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(self.child.id() as i32),
            nix::sys::signal::Signal::SIGTERM,
        )
        .unwrap();
        #[cfg(windows)]
        assert_eq!(self.send("POST", "/session/stop", &json!({})).0, 200);
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "the daemon did not end");
            sleep(Duration::from_millis(20));
        };
        assert!(status.success());
        std::mem::replace(&mut self.root, tempfile::tempdir().unwrap())
    }
}
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn home() -> TempDir {
    tempfile::tempdir().unwrap()
}

/// A model that answers one request at a time.
struct Model(TcpListener);
impl Model {
    fn new() -> (Self, Value) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let config = json!({"models":{"bot":{"model":"small","provider":"openai_compatible",
            "base_url":url,"api_key":SECRET,"context_window":16384}},"model_order":["bot"]});
        (Self(listener), config)
    }
    /// The next chat request, answered with `text`.
    fn answer(&self, text: &str) -> Value {
        self.0.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(Instant::now() < deadline, "no request reached the model");
            let Ok((mut stream, _)) = self.0.accept() else {
                sleep(Duration::from_millis(5));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            let (head, body) = request(&mut stream);
            // The daemon first asks whether the service is busy.
            if head.starts_with("GET ") {
                let none =
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                stream.write_all(none.as_bytes()).unwrap();
                continue;
            }
            assert!(head.contains(&format!("Bearer {SECRET}")));
            let row = json!({"choices":[{"delta":{"content":text},"finish_reason":"stop"}],
                "usage":{"prompt_tokens":50,"completion_tokens":10}});
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {row}\r\n\r\ndata: [DONE]\r\n\r\n"
            )
            .unwrap();
            return body;
        }
    }
}
fn request(stream: &mut TcpStream) -> (String, Value) {
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut reader = BufReader::new(stream);
    let (mut head, mut size) = (String::new(), 0);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            size = value.trim().parse().unwrap();
        }
        head += &line;
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body).unwrap();
    (head, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

#[test]
fn only_the_holder_of_the_token_is_served() {
    let d = Daemon::start(home(), &Value::Null);
    let ask = |host: &str, extra: &str| {
        let mut stream = TcpStream::connect(&d.address).unwrap();
        write!(
            stream,
            "GET /settings HTTP/1.1\r\nHost: {host}\r\n{extra}Connection: close\r\n\r\n"
        )
        .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        reply.split(' ').nth(1).unwrap().to_owned()
    };
    let token = format!("Authorization: Bearer {}\r\n", d.token);
    assert_eq!(ask(&d.address, &token), "200");
    assert_eq!(ask(&d.address, ""), "401");
    assert_eq!(ask(&d.address, "Authorization: Bearer wrong\r\n"), "401");
    assert_eq!(ask("elsewhere", &token), "403");
    let page = format!("{token}Origin: http://{}\r\n", d.address);
    assert_eq!(ask(&d.address, &page), "403");
}

#[test]
fn stored_files_are_private_and_end_with_the_session() {
    let (_model, config) = Model::new();
    let d = Daemon::start(home(), &config);
    let session = folder(d.root.path(), "Session");
    assert!(SessionDir::open(&session).unwrap().is_private().unwrap());
    let changed = d.send("POST", "/ui", &json!({"changes":{"robot_style":"nixie"}}));
    assert_eq!(changed.0, 200, "{}", changed.1);
    let settings = folder(d.root.path(), "Settings").join("config.json");
    for file in [
        session.join("token"),
        session.join("daemon.json"),
        settings.clone(),
    ] {
        let facts = disk::facts_at(&file).unwrap();
        assert!(facts.private && facts.mine, "{}", file.display());
    }
    // The key stays in the file. No client ever sees it.
    assert!(fs::read_to_string(&settings).unwrap().contains(SECRET));
    assert!(!d.get("/settings").to_string().contains(SECRET));
    let root = d.stop();
    assert!(!session.join("token").exists() && !session.join("daemon.json").exists());
    let d = Daemon::again(root);
    assert_eq!(d.get("/health")["ui"]["robot_style"], "nixie");
}

#[test]
fn one_session_has_one_daemon() {
    let d = Daemon::start(home(), &Value::Null);
    let second = daemon(d.root.path())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(!second.status.success());
    assert_eq!(d.get("/health")["pid"], d.child.id());
    // One that was ended by force does not keep the next from starting.
    let mut d = d;
    d.child.kill().unwrap();
    d.child.wait().unwrap();
    let root = std::mem::replace(&mut d.root, home());
    let next = Daemon::again(root);
    assert_eq!(next.get("/health")["status"], "idle");
}

#[test]
fn a_conversation_is_answered_and_kept() {
    let (model, config) = Model::new();
    let d = Daemon::start(home(), &config);
    let (address, token) = (d.address.clone(), d.token.clone());
    let chat = std::thread::spawn(move || {
        let agent: ureq::Agent = ureq::Agent::config_builder().proxy(None).build().into();
        let reply = agent
            .post(format!("http://{address}/ask"))
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .send(json!({"message":"Say hello, Ä 🦀"}).to_string())
            .unwrap();
        BufReader::new(reply.into_body().into_reader())
            .lines()
            .map_while(Result::ok)
            .filter_map(|l| serde_json::from_str::<Value>(l.strip_prefix("data: ")?).ok())
            .collect::<Vec<_>>()
    });
    let asked = model.answer("Hello from the model");
    let events = chat.join().unwrap();
    let last = asked["messages"].as_array().unwrap().last().unwrap();
    assert!(last["content"].to_string().contains("Say hello, Ä 🦀"));
    assert!(
        events
            .iter()
            .any(|e| e.to_string().contains("Hello from the model"))
    );
    assert!(!events.iter().any(|e| e["type"] == "error"), "{events:?}");
    // Without protection for them, no command or program is offered to a model.
    if cfg!(windows) {
        let offered = asked["tools"].to_string();
        for name in ["run_command", "run_in_terminal", "trash_path", "launch_app"] {
            assert!(!offered.contains(&format!("\"{name}\"")), "{name}");
        }
        assert!(offered.contains("\"calculate\""));
    }
    let root = d.stop();
    let d = Daemon::again(root);
    let saved = d.get("/conversations");
    let id = saved["conversations"][0]["id"].as_str().unwrap().to_owned();
    let text = d.get(&format!("/conversation?id={id}")).to_string();
    assert!(text.contains("Hello from the model"), "{text}");
    let gone = d.send("POST", "/conversations/delete", &json!({"id":id}));
    assert_eq!(gone.0, 200, "{}", gone.1);
    assert_eq!(d.get("/conversations")["conversations"], json!([]));
}

#[test]
fn private_places_are_never_searched_or_opened() {
    let root = home();
    let docs = root.path().join("Documents");
    fs::create_dir(&docs).unwrap();
    let letter = docs.join("Café tax 2026.txt");
    fs::write(&letter, "x").unwrap();
    let config = json!({"tool_servers":{"files":{"command":"happy-bot",
        "args":["file-index-serve","--index","folders"],"read_only":true}},
        "roles":{"file_search":{"server":"files","tool":"find_files"}}});
    let d = Daemon::start(root, &config);
    let found = |text: &str| {
        let reply = d.get(&format!("/search?q={text}"));
        let hits = reply["hits"]
            .as_array()
            .unwrap_or_else(|| panic!("{reply}"));
        hits.iter()
            .map(|hit| PathBuf::from(hit["location"].as_str().unwrap()))
            .collect::<Vec<_>>()
    };
    let same = |a: &Path| disk::identity(a) == disk::identity(&letter);
    assert!(found("tax%202026").iter().any(|hit| same(hit)));
    assert_eq!(found("config.json"), Vec::<PathBuf>::new());
    let open = |path: &Path| {
        let (status, reply) = d.send("POST", "/open", &json!({"location":path}));
        assert!(status >= 400, "{} {reply}", path.display());
        reply["code"].as_str().unwrap_or_default().to_owned()
    };
    // An allowed one gets further. Here Linux has no program to open it with;
    // Windows would open a window, which `tests/windows/app.py` checks.
    if !cfg!(windows) {
        assert_eq!(open(&letter), "unavailable");
    }
    let config = folder(d.root.path(), "Settings").join("config.json");
    let token = folder(d.root.path(), "Session").join("token");
    let mut private = vec![config.clone(), token.clone()];
    if cfg!(windows) {
        // The same file, spelled differently.
        private.push(config.to_str().unwrap().to_uppercase().into());
        private.push(config.to_str().unwrap().replace('\\', "/").into());
        private.push(format!(r"\\?\{}", token.display()).into());
        private.push(format!(r"{}::$DATA", token.display()).into());
        private.push(format!("{}.", config.display()).into());
    }
    let alias = docs.join("notes.json");
    fs::hard_link(&config, &alias).unwrap();
    private.push(alias);
    for path in private {
        assert_eq!(open(&path), "invalid", "{}", path.display());
    }
}

/// What is missing says so, instead of failing or pretending.
#[cfg(windows)]
#[test]
fn features_that_are_missing_say_so() {
    let d = Daemon::start(home(), &Value::Null);
    for (method, path) in [
        ("POST", "/screenshot"),
        ("POST", "/typing/allow"),
        ("POST", "/library/use"),
        ("POST", "/quick/app"),
        ("POST", "/searxng"),
        ("POST", "/storage"),
    ] {
        let (status, reply) = d.send(method, path, &json!({"folder":"C:\\","kind":"history"}));
        assert_eq!(status, 503, "{path} {reply}");
        assert_eq!(reply["code"], "unavailable", "{path}");
    }
    assert_eq!(d.get("/app")["running"], false);
    assert_eq!(d.get("/storage?kind=history")["readonly"], true);
}
