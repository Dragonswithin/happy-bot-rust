//! A daemon with a home of its own and a scripted model, for `session.rs`.
//!
//! `Daemon` starts the real program below a temporary home, talks to it as the
//! app does, and ends it when dropped. `Model` is a small server that answers
//! the requests of the daemon with what a test says. `Daemon::tool` lets this
//! model use one tool and reports what happened. `Desk` joins both with a folder
//! of documents. Linux and Windows share all of it.
use happy_bot_platform::disk;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::mpsc,
    thread::sleep,
    time::{Duration, Instant},
};
use tempfile::TempDir;

pub(super) const SECRET: &str = "Secret-Model-Key";

/// Where the daemon keeps its files below the temporary home.
pub(super) fn folder(root: &Path, name: &str) -> PathBuf {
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
pub(super) fn daemon(root: &Path) -> Command {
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
        // The mail servers of the tests are on this computer and speak plain text.
        .env("HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK", "1")
        .env_remove("WAYLAND_DISPLAY");
    // No program of this computer may answer, least of all one that opens files.
    #[cfg(unix)]
    command.env("PATH", root.join("bin"));
    command
}
pub(super) struct Daemon {
    pub(super) child: Child,
    pub(super) root: TempDir,
    pub(super) address: String,
    pub(super) token: String,
}
impl Daemon {
    pub(super) fn start(root: TempDir, config: &Value) -> Self {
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
    pub(super) fn again(root: TempDir) -> Self {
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
    pub(super) fn send(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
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
    pub(super) fn get(&self, path: &str) -> Value {
        let (status, value) = self.send("GET", path, &Value::Null);
        assert_eq!(status, 200, "{path} {value}");
        value
    }
    /// Send a message to the assistant. The events of the answer arrive in turn.
    pub(super) fn ask(&self, message: &str) -> mpsc::Receiver<Value> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .build()
            .into();
        let request = agent
            .post(format!("http://{}/ask", self.address))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json");
        let body = json!({"message":message}).to_string();
        let (send, events) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reply = request.send(body).unwrap();
            let status = reply.status();
            if status != 200 {
                panic!("{status} {:?}", reply.body_mut().read_to_string());
            }
            BufReader::new(reply.into_body().into_reader())
                .lines()
                .map_while(Result::ok)
                .filter_map(|line| serde_json::from_str(line.strip_prefix("data: ")?).ok())
                .try_for_each(|event| send.send(event))
        });
        events
    }
    /// Let the model use one tool, and answer the question that may come first
    /// with `decision`.
    pub(super) fn tool(&self, model: &Model, name: &str, args: &Value, decision: &str) -> Used {
        let events = self.ask("Please do it.");
        let offered = model.call(name, args)["tools"].to_string();
        assert!(
            offered.contains(&format!("\"{name}\"")),
            "{name} is not offered"
        );
        let mut used = Used::default();
        let next = || events.recv_timeout(Duration::from_secs(20)).ok();
        while let Some(event) = next() {
            match event["type"].as_str() {
                Some("approval_required") => {
                    let choice = json!({"id":event["id"],"decision":decision});
                    assert_eq!(self.send("POST", "/approve", &choice).0, 200);
                    used.asked = event["detail"].as_str().unwrap_or_default().to_owned();
                    if decision != "allow" {
                        break;
                    }
                }
                Some("tool_result") => {
                    used.ok = event["ok"] == true;
                    used.text = event["text"].as_str().unwrap_or_default().to_owned();
                    model.answer("Done.");
                    break;
                }
                Some("error") => panic!("{name} {event}"),
                _ => (),
            }
        }
        while next().is_some() {}
        used
    }
    /// Ask it to end, and give back its home.
    pub(super) fn stop(mut self) -> TempDir {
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
pub(super) fn home() -> TempDir {
    tempfile::tempdir().unwrap()
}

/// A daemon, its model and a Documents folder with nothing in it.
pub(super) struct Desk {
    pub(super) daemon: Daemon,
    pub(super) model: Model,
    pub(super) docs: PathBuf,
}
impl Desk {
    pub(super) fn new() -> Self {
        Self::with(|_, _| ())
    }
    /// `change` completes the settings. It also gets the Documents folder.
    pub(super) fn with(change: impl FnOnce(&mut Value, &Path)) -> Self {
        let (model, mut config) = Model::new();
        let root = home();
        // The long form of the name, which the answers use on Windows.
        let docs = happy_bot_platform::disk::canonicalize(root.path())
            .unwrap()
            .join("Documents");
        fs::create_dir(&docs).unwrap();
        change(&mut config, &docs);
        Self {
            daemon: Daemon::start(root, &config),
            model,
            docs,
        }
    }
    /// Use a tool that nobody has to be asked about.
    pub(super) fn quiet(&self, name: &str, args: Value) -> String {
        let used = self.daemon.tool(&self.model, name, &args, "deny");
        assert!(used.ok, "{name} {used:?}");
        assert_eq!(used.asked, "", "{name} asked");
        used.text
    }
    /// Use a tool after a person allowed it.
    pub(super) fn allowed(&self, name: &str, args: Value) -> String {
        let used = self.daemon.tool(&self.model, name, &args, "allow");
        assert!(used.ok && !used.asked.is_empty(), "{name} {used:?}");
        used.text
    }
    pub(super) fn refused(&self, name: &str, args: Value) -> String {
        let used = self.daemon.tool(&self.model, name, &args, "allow");
        assert!(!used.ok, "{name} {used:?}");
        used.text
    }
    /// Undo the latest change. Only what removes something is asked about.
    pub(super) fn undo(&self) {
        let used = self
            .daemon
            .tool(&self.model, "undo_change", &json!({}), "allow");
        assert!(used.ok, "{used:?}");
    }
    pub(super) fn at(&self, name: &str) -> PathBuf {
        name.split('/')
            .fold(self.docs.clone(), |path, part| path.join(part))
    }
    pub(super) fn read(&self, name: &str) -> String {
        fs::read_to_string(self.at(name)).unwrap()
    }
}

/// What came of one tool.
#[derive(Debug, Default)]
pub(super) struct Used {
    pub(super) ok: bool,
    /// What the model read.
    pub(super) text: String,
    /// Why the person was asked first. Empty when nobody was.
    pub(super) asked: String,
}

/// A model that answers one request at a time.
pub(super) struct Model(TcpListener);
impl Model {
    pub(super) fn new() -> (Self, Value) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let config = json!({"models":{"bot":{"model":"small","provider":"openai_compatible",
            "base_url":url,"api_key":SECRET,"context_window":16384}},"model_order":["bot"]});
        (Self(listener), config)
    }
    /// The next chat request, answered with `text`.
    pub(super) fn answer(&self, text: &str) -> Value {
        self.reply(json!({"delta":{"content":text},"finish_reason":"stop"}))
    }
    /// The next chat request, answered with the use of a tool.
    pub(super) fn call(&self, name: &str, args: &Value) -> Value {
        let function = json!({"name":name,"arguments":args.to_string()});
        let calls = json!([{"index":0,"id":"call_one","function":function}]);
        self.reply(json!({"delta":{"tool_calls":calls},"finish_reason":"tool_calls"}))
    }
    fn reply(&self, choice: Value) -> Value {
        self.0.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            assert!(Instant::now() < deadline, "no request reached the model");
            let Ok((mut stream, _)) = self.0.accept() else {
                sleep(Duration::from_millis(5));
                continue;
            };
            stream.set_nonblocking(false).unwrap();
            let (head, body) = received(&mut stream);
            // The daemon first asks whether the service is busy.
            if head.starts_with("GET ") {
                let none =
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                stream.write_all(none.as_bytes()).unwrap();
                continue;
            }
            assert!(head.contains(&format!("Bearer {SECRET}")));
            let row = json!({"choices":[choice],
                "usage":{"prompt_tokens":50,"completion_tokens":10}});
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {row}\r\n\r\ndata: [DONE]\r\n\r\n"
            )
            .unwrap();
            return serde_json::from_slice(&body).unwrap();
        }
    }
}
/// The head and the body of one HTTP request.
pub(super) fn received(stream: &mut TcpStream) -> (String, Vec<u8>) {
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
    (head, body)
}
