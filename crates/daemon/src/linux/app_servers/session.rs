//! Kept MCP sessions with applications' own tool servers.
//!
//! One process per server (`KEPT`, by the server's identity) serves every chat
//! in turn, so a document opened by one call is there for the next. It starts
//! with the first tool call, and ends `IDLE` after the last one, when
//! its settings change (`retain`) or with the daemon. Work the application had
//! not saved is lost then; the next reply starts with `RESTARTED` so the model
//! does not assume the document is still open.
//!
//! A reader task parses replies and a writer task owns the process's input, so
//! dropping a call (Stop, a timeout) never cuts a message in half: the late
//! reply is skipped by its ID and the application is told the request was
//! cancelled. `bwrap --die-with-parent` follows the thread that started it, so
//! `Live::start` must run on a runtime worker, never on the blocking pool.
use super::super::{
    api::{Fault, Result},
    search::{self, MAX_REPLY, PROTOCOL},
    tools::sandbox::{self, Access},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    process::Stdio,
    sync::{Arc, LazyLock, Mutex, Weak},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command},
    sync::mpsc,
};

const IDLE: Duration = Duration::from_secs(30 * 60);
const CHECK_IDLE: Duration = Duration::from_secs(60);
const START: Duration = Duration::from_secs(20);
const MAX_GUIDE_CHARS: usize = 1500;
const MAX_ERROR_CHARS: usize = 400;
const RESTARTED: &str = "(The app was started again since the last step. Documents that were open and changes that were not saved are gone; open the file again.)";

/// How to start an application's server.
pub(super) struct Launch {
    pub title: String,
    pub command: Vec<String>,
    /// Added inside the sandbox through a private file, never as arguments.
    pub env: BTreeMap<String, String>,
    pub local_only: bool,
}
enum Problem {
    /// The application ended or closed its output.
    Closed,
    Late,
    Refused(String),
}
struct Live {
    write: mpsc::Sender<Value>,
    replies: mpsc::Receiver<Value>,
    /// The last thing the application printed as an error.
    said: Arc<Mutex<String>>,
    next: u64,
    child: Child,
}
struct Slot {
    live: Option<Live>,
    /// An earlier session ended, so its open documents are gone.
    lost: bool,
    used: Instant,
}
type Shared = Arc<tokio::sync::Mutex<Slot>>;
static KEPT: LazyLock<Mutex<BTreeMap<String, Shared>>> = LazyLock::new(Default::default);
static GUIDES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// Tells the application when a request is abandoned.
struct Pending {
    write: mpsc::Sender<Value>,
    id: Option<u64>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            let _ = self.write.try_send(json!({"jsonrpc":"2.0","method":"notifications/cancelled",
                "params":{"requestId":id,"reason":"The user stopped this step or it took too long."}}));
        }
    }
}

async fn write_all(mut input: ChildStdin, mut messages: mpsc::Receiver<Value>) {
    while let Some(message) = messages.recv().await {
        let mut line = message.to_string().into_bytes();
        line.push(b'\n');
        if input.write_all(&line).await.is_err() {
            break;
        }
    }
}
/// Forward replies; answer the few requests a server may send to a client.
async fn read_all(output: ChildStdout, replies: mpsc::Sender<Value>, write: mpsc::Sender<Value>) {
    let mut output = BufReader::new(output);
    let mut line = vec![];
    loop {
        line.clear();
        let mut bounded = (&mut output).take(MAX_REPLY as u64 + 1);
        match bounded.read_until(b'\n', &mut line).await {
            Ok(n) if n > 0 && n <= MAX_REPLY => (),
            _ => break,
        }
        let Ok(message) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let answered = match (message["method"].as_str(), message.get("id")) {
            (None, Some(_)) => replies.send(message).await,
            (Some("ping"), Some(id)) => {
                write
                    .send(json!({"jsonrpc":"2.0","id":id,"result":{}}))
                    .await
            }
            (Some(_), Some(id)) => {
                write
                    .send(json!({"jsonrpc":"2.0","id":id,
                        "error":{"code":-32601,"message":"Not supported by this client."}}))
                    .await
            }
            _ => Ok(()),
        };
        if answered.is_err() {
            break;
        }
    }
}
async fn hear(errors: ChildStderr, said: Arc<Mutex<String>>) {
    let mut errors = BufReader::new(errors);
    let mut line = vec![];
    loop {
        line.clear();
        match (&mut errors).take(8192).read_until(b'\n', &mut line).await {
            Ok(n) if n > 0 => (),
            _ => break,
        }
        let text = String::from_utf8_lossy(&line);
        if !text.trim().is_empty() {
            *said.lock().unwrap() = text.trim().chars().take(MAX_ERROR_CHARS).collect();
        }
    }
}

impl Live {
    /// Start the application's server and shake hands; returns its usage advice too.
    async fn start(launch: &Launch) -> Result<(Self, String)> {
        let failed = |why: &str| {
            Fault::failed(format!(
                "{} could not start its tools{}",
                launch.title,
                if why.is_empty() {
                    ".".to_owned()
                } else {
                    format!(": {why}")
                }
            ))
        };
        let (command, local_only) = (launch.command.clone(), launch.local_only);
        let line = tokio::task::spawn_blocking(move || {
            sandbox::application(&command, Access::Work { local_only })
        })
        .await
        .map_err(|_| failed(""))??;
        let mut command = Command::new(&line[0]);
        // The server's own variables follow the sandbox's cleared environment.
        let program = line.iter().position(|a| a == "--").unwrap_or(line.len());
        command.args(&line[1..program]);
        let private = search::environment(&mut command, &launch.env)?;
        let mut child = command
            .args(&line[program..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| failed(""))?;
        drop(private);
        let (write, messages) = mpsc::channel(16);
        let (forward, replies) = mpsc::channel(16);
        let said = Arc::new(Mutex::new(String::new()));
        tokio::spawn(write_all(child.stdin.take().unwrap(), messages));
        tokio::spawn(read_all(
            child.stdout.take().unwrap(),
            forward,
            write.clone(),
        ));
        let hearing = tokio::spawn(hear(child.stderr.take().unwrap(), said.clone()));
        let mut live = Self {
            write,
            replies,
            said,
            next: 1,
            child,
        };
        let hello = json!({"protocolVersion":PROTOCOL,"capabilities":{},
            "clientInfo":{"name":"happy-bot","version":env!("CARGO_PKG_VERSION")}});
        let about = match live.request("initialize", hello, START).await {
            Ok(about) => about,
            Err(Problem::Refused(why)) => return Err(failed(&why)),
            Err(Problem::Late) => return Err(failed("it did not answer in time.")),
            Err(Problem::Closed) => {
                // Its last words are the reason; they may arrive after the output closed.
                let _ = tokio::time::timeout(Duration::from_secs(1), hearing).await;
                let why = live.said.lock().unwrap().clone();
                return Err(failed(&why));
            }
        };
        let _ = live
            .write
            .send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await;
        let guide = about["instructions"].as_str().unwrap_or_default().trim();
        Ok((live, guide.chars().take(MAX_GUIDE_CHARS).collect()))
    }
    async fn request(
        &mut self,
        method: &str,
        params: Value,
        limit: Duration,
    ) -> std::result::Result<Value, Problem> {
        let id = self.next;
        self.next += 1;
        let mut pending = Pending {
            write: self.write.clone(),
            id: Some(id),
        };
        let exchange = async {
            self.write
                .send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
                .await
                .map_err(|_| Problem::Closed)?;
            loop {
                let mut reply = self.replies.recv().await.ok_or(Problem::Closed)?;
                // Anything else is the late reply to an abandoned request.
                if reply["id"] == id {
                    return if reply["result"].is_object() {
                        Ok(reply["result"].take())
                    } else {
                        let why = reply["error"]["message"].as_str().unwrap_or_default();
                        Err(Problem::Refused(
                            why.chars().take(MAX_ERROR_CHARS).collect(),
                        ))
                    };
                }
            }
        };
        let outcome = tokio::time::timeout(limit, exchange)
            .await
            .unwrap_or(Err(Problem::Late));
        if !matches!(outcome, Err(Problem::Late)) {
            pending.id = None;
        }
        outcome
    }
    fn ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}

fn slot(key: &str) -> Shared {
    KEPT.lock()
        .unwrap()
        .entry(key.to_owned())
        .or_insert_with(|| {
            Arc::new(tokio::sync::Mutex::new(Slot {
                live: None,
                lost: false,
                used: Instant::now(),
            }))
        })
        .clone()
}
fn remember(key: &str, guide: String) {
    GUIDES.lock().unwrap().insert(key.to_owned(), guide);
}
/// End a session nobody used for `IDLE`.
async fn expire(slot: Weak<tokio::sync::Mutex<Slot>>) {
    loop {
        tokio::time::sleep(CHECK_IDLE).await;
        let Some(slot) = slot.upgrade() else { break };
        // A held lock is a running step.
        let Ok(mut slot) = slot.try_lock() else {
            continue;
        };
        if slot.live.is_none() {
            break;
        }
        if slot.used.elapsed() >= IDLE {
            slot.live = None;
            break;
        }
    }
}
/// Call one tool, starting the application's session when it is not running.
pub(super) async fn call(key: &str, launch: Launch, params: Value, limit: Duration) -> Result {
    let title = &launch.title;
    let shared = slot(key);
    let mut slot = tokio::time::timeout(limit, shared.lock())
        .await
        .map_err(|_| Fault::failed(format!("{title} is still busy with an earlier step.")))?;
    if slot.live.as_mut().is_some_and(Live::ended) {
        slot.live = None;
    }
    let mut again = false;
    if slot.live.is_none() {
        let (live, guide) = Live::start(&launch).await?;
        remember(key, guide);
        again = std::mem::replace(&mut slot.lost, true);
        slot.live = Some(live);
        tokio::spawn(expire(Arc::downgrade(&shared)));
    }
    let outcome = slot
        .live
        .as_mut()
        .unwrap()
        .request("tools/call", params, limit)
        .await;
    slot.used = Instant::now();
    match outcome {
        Ok(mut result) => {
            if again && let Some(content) = result["content"].as_array_mut() {
                content.insert(0, json!({"type":"text","text":RESTARTED}));
            }
            Ok(result)
        }
        Err(Problem::Refused(why)) => Err(Fault::failed(if why.is_empty() {
            format!("{title} refused this step.")
        } else {
            why
        })),
        Err(Problem::Late) => Err(Fault::failed(format!(
            "{title} did not finish this step in {} seconds and was asked to stop it. Check what it did before trying again.",
            limit.as_secs()
        ))),
        Err(Problem::Closed) => {
            slot.live = None;
            Err(Fault::failed(format!(
                "{title} closed unexpectedly. Changes that were not saved are gone; open the file again."
            )))
        }
    }
}
/// The tools the application offers, without leaving a session behind.
pub(super) async fn list(key: &str, launch: Launch) -> Result {
    let running = KEPT.lock().unwrap().get(key).cloned();
    if let Some(running) = running
        && let Ok(mut slot) = running.try_lock()
        && let Some(live) = slot.live.as_mut()
        && let Ok(found) = live.request("tools/list", json!({}), START).await
    {
        return Ok(found);
    }
    let (mut live, guide) = Live::start(&launch).await?;
    remember(key, guide);
    match live.request("tools/list", json!({}), START).await {
        Ok(found) => Ok(found),
        Err(_) => Err(Fault::failed(format!(
            "{} did not list its tools.",
            launch.title
        ))),
    }
}
pub(super) fn guide(key: &str) -> String {
    GUIDES.lock().unwrap().get(key).cloned().unwrap_or_default()
}
/// Forget every session not in `keep`. A running step finishes first.
pub(super) fn retain(keep: &[String]) {
    KEPT.lock().unwrap().retain(|key, _| keep.contains(key));
}
