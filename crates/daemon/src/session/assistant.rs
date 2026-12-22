//! `POST /ask`: one chat turn (`ask_stream.stream_ask`). `serve` checks the
//! request in the reference order (message, models, project folder,
//! attachments), stores the user's message and runs the turn; `assistant::chain`
//! chooses and runs the models, `context` builds each request and
//! `tools::dispatch` runs the calls. Each ask owns a bounded event queue, and
//! `turns::Registry` keeps every event as well. The desktop's turn ends when its
//! reader hangs up. A phone's turn (`start`) goes on without one and is read from
//! the registry.
//! Cancelling stops provider I/O and pending approvals. A committed writer
//! finishes before the turn closes. Interrupted calls of uncertain outcome
//! remain distinct from those never started. A request opened from an
//! application stores the `app_facts` background note on the user's message
//! and carries the chosen Help screenshot for one turn.
use super::{
    Session, accounting,
    api::{self, Fault, Input, Result},
    attachments::{self, Files},
    context,
    history::Chat,
    provider::{self, Usage},
    tools,
    turns::{Client, Ending, Running},
};
use axum::{body::Body, http::Response};
use happy_bot_core::schema::Model;
use serde_json::{Value, json};
use std::{collections::BTreeSet, convert::Infallible, sync::Arc, time::Instant};
use tokio::sync::mpsc;

mod chain;
mod cues;

/// Maximum Unicode scalar values in the trimmed user message.
const MAX_MESSAGE_CHARS: usize = 20000;
/// A dry run adds instructions for this turn without modifying the user's text.
const DRY_RUN_PREFIX: &str = "Dry run: do not change anything (only look-up tools are available). Look up what you need, then list exactly the steps you would take for this request, one per line:\n";
/// Where a turn's events go: into the registry, then to the turn's own reader.
#[derive(Clone)]
struct Events {
    reader: mpsc::Sender<Value>,
    running: Arc<Running>,
}
async fn send(tx: &Events, event: &Value) -> Result<()> {
    tx.running.record(event);
    tx.reader
        .send(event.clone())
        .await
        .map_err(|_| Fault::new("cancelled", "The client disconnected."))
}
/// What the chat says when Happy Bot's own engine got stuck; the panel adds
/// the restart button and shows the engine's words as `detail`.
const STUCK_ENGINE: &str = "Happy Bot's local model got stuck and stopped in the middle of the reply. Restart it, then send your request again.";
fn error(e: Fault, name: &str) -> Value {
    if e.code == "local_engine_stuck" {
        return json!({"type":"error","code":e.code,"message":STUCK_ENGINE,"detail":e.message,"model":name});
    }
    json!({"type":"error","code":e.code,"message":e.message,"model":name})
}

pub(super) struct Turn {
    pub session: Arc<Session>,
    pub chat: Chat,
    tx: Events,
    pub(super) dry: bool,
    buttons: bool,
    /// A Help chat: the model walks the user through it.
    walkthrough: bool,
    /// The answering model may hand the request on (`delegate_to_model`).
    router: bool,
    /// The model that delegated this request to the answering one.
    delegated_from: Option<String>,
    files: Files,
    model: String,
    pub connected: tools::Connected,
    pub actions: Vec<Value>,
    /// Identical consecutive calls, counted across the models of a turn.
    pub repeats: tools::Repeats,
    /// `name:arguments` of each change that succeeded in this turn.
    pub succeeded: BTreeSet<String>,
    pub progress: Arc<tools::gate::Progress>,
    pub running_call: Option<Value>,
    /// The answering model has written visible text in its attempt.
    pub answered: bool,
    /// The buttons-without-an-answer reminder was given in this attempt.
    pub asked_for_answer: bool,
    /// The answering model is hosted, so tool results are redacted.
    pub redact: bool,
    /// The answering model showed it is working (thinking, text or a call).
    progressed: bool,
    /// The sounds this turn's events play.
    cues: cues::Cues,
    usage: Usage,
    requests: usize,
    cost: Option<f64>,
    charges: Vec<Value>,
}
pub(super) enum Next {
    Continue,
    Finish(&'static str),
    Delegate(String),
}
impl provider::Sink for Turn {
    async fn fragment(&mut self, event: Value) -> Result<()> {
        self.emit(event).await
    }
}
impl Turn {
    fn new(session: Arc<Session>, chat: Chat, tx: Events, model: String) -> Self {
        Self {
            chat,
            session,
            tx,
            dry: false,
            buttons: false,
            walkthrough: false,
            router: false,
            delegated_from: None,
            files: Files::default(),
            model,
            connected: Default::default(),
            actions: vec![],
            repeats: Default::default(),
            succeeded: Default::default(),
            progress: Default::default(),
            running_call: None,
            answered: false,
            asked_for_answer: false,
            redact: false,
            progressed: false,
            cues: cues::Cues::new(false, false, 0),
            usage: Usage::default(),
            requests: 0,
            cost: Some(0.),
            charges: vec![],
        }
    }
    pub(super) fn external(session: Arc<Session>) -> Result<Self> {
        let (reader, _) = mpsc::channel(1);
        let tx = Events {
            reader,
            running: Running::unlisted(),
        };
        Ok(Self::new(
            session,
            Chat::new("Connected program")?,
            tx,
            String::new(),
        ))
    }
    /// The turn's entry in the registry: its id, who asked and who may see it.
    pub(super) fn running(&self) -> &Arc<Running> {
        &self.tx.running
    }

    pub async fn emit(&mut self, event: Value) -> Result<()> {
        if matches!(
            event["type"].as_str(),
            Some("thinking" | "text_delta" | "tool_call")
        ) && event["origin"] != "application"
        {
            self.progressed = true;
        }
        self.chat.record(event.clone());
        let ui = self.session.settings().value.ui.clone();
        self.cues.after(&ui, &event);
        send(&self.tx, &event).await
    }
    fn done(&self, stop: &str) -> Value {
        let mut usage = json!(self.usage);
        usage["requests"] = self.requests.into();
        let model = &self
            .session
            .settings()
            .value
            .models
            .get(&self.model)
            .map(|m| m.model.clone())
            .unwrap_or_default();
        json!({"type":"done","stop":stop,"model":self.model,"model_id":model,"actions":self.actions,"usage":usage,"cost":self.cost,"charges":self.charges})
    }
    /// One model request for the answering model. `hint` is added to the
    /// system message for this request only; `closing` asks, without tools,
    /// for a report once the steps are used up (`agent_loop.STEP_LIMIT_HINT`).
    async fn request(
        &mut self,
        m: &Model,
        specs: &[Value],
        hint: &str,
        closing: Option<&str>,
    ) -> Result<provider::Reply> {
        let name = self.model.clone();
        let c = &self.session.settings().value;
        let Some(current) = c.models.get(&name).filter(|current| {
            m.base_url == current.base_url
                && m.model == current.model
                && m.provider == current.provider
                && m.own_server == current.own_server
                && (!c.agent.local_only || current.private())
        }) else {
            return Err(Fault::new(
                "conflict",
                "Model settings changed during this request. Please try again.",
            ));
        };
        accounting::check(&name, current)?;
        let more = context::Additions {
            walkthrough: self.walkthrough,
            router: self.router,
            handoff: self
                .delegated_from
                .as_deref()
                .map(|from| (name.as_str(), from)),
        };
        let (mut messages, mut meter) = context::prepare(
            &self.session,
            Some(&self.chat),
            m,
            specs,
            &self.files,
            &more,
        )?;
        if let Value::String(system) = &mut messages[0]["text"] {
            if self.dry {
                system.push_str("\n\n");
                system.push_str(DRY_RUN_PREFIX.trim_end());
            }
            if !hint.is_empty() {
                system.push_str("\n\n");
                system.push_str(hint);
            }
        }
        if let Some(closing) = closing {
            messages.push(json!({"role":"user","text":closing}));
        } else {
            meter["model"] = name.clone().into();
            self.emit(meter.clone()).await?;
        }
        let response = provider::converse(&name, current, &messages, specs, self).await?;
        self.requests += 1;
        self.usage += response.usage;
        let usage = response.usage;
        if closing.is_none() && usage.input_tokens > 0 {
            meter["used"] = usage.input_tokens.into();
            meter["estimated"] = false.into();
            self.emit(meter).await?;
        }
        let cost = response.cost;
        self.cost = self.cost.zip(cost).map(|(total, n)| total + n);
        if let Some(warning) = response.warning {
            self.emit(json!({"type":"notice","message":warning}))
                .await?;
        }
        self.charges
            .push(json!({"model":name,"model_id":m.model,"cost":cost,"usage":usage}));
        Ok(response)
    }
}

async fn serve(
    session: Arc<Session>,
    r: Input,
    tx: Events,
    mut stopping: tokio::sync::watch::Receiver<bool>,
) -> Result<()> {
    let started = Instant::now();
    let message = r.arg("message").trim();
    if message.is_empty() {
        return Err(Fault::invalid("message is required"));
    }
    if message.chars().nth(MAX_MESSAGE_CHARS).is_some() {
        return Err(Fault::invalid(
            "Messages can contain up to 20,000 characters. Shorten this message or split it into parts.",
        ));
    }
    let snapshot = session.settings();
    let config = &snapshot.value;
    let chosen = r.arg("model").to_owned();
    let (mut chain, skipped) = chain::usable(config, &chosen)?;
    let workspace = if let Some(path) = r.body.get("workspace") {
        if config
            .agent
            .disabled_tool_groups
            .iter()
            .any(|g| g == "files")
        {
            return Err(Fault::invalid(
                "Project folders are turned off with file tools.",
            ));
        }
        Some(tools::workspace(path.as_str().unwrap_or_default())?)
    } else {
        None
    };
    let files = if let Some(paths) = r.body.get("attachments") {
        attachments::load(&session, paths).await?
    } else {
        // Only a phone's own turn can name uploads, and only its own.
        super::phone::attached(&session, &tx.running.client, &r.body["uploads"]).await?
    };
    if !files.matches(&r.body["attachment_digests"]) {
        return Err(Fault::new(
            "attachment",
            "An attachment changed after preview. Remove it and attach it again.",
        ));
    }
    // Extraction can block on an external reader. Never reroute attachments
    // to a replacement model while that reader is running.
    if !files.previews.is_empty() && !Arc::ptr_eq(&snapshot, &session.settings()) {
        return Err(Fault::new(
            "conflict",
            "Settings changed while preparing the attachments. Review them and try again.",
        ));
    }
    if !files.images.is_empty() {
        chain.retain(|name| config.models.get(name).is_some_and(|m| m.vision));
        if chain.is_empty() {
            return Err(Fault::new(
                "attachment",
                "Choose a model with vision or remove the image.",
            ));
        }
    }
    let owner = session.clone();
    let id = r.arg("conversation_id").to_owned();
    let ephemeral = r.flag("ephemeral");
    let request = message.to_owned();
    let (mut chat, claim) =
        api::blocking(move || owner.archive.claim(&id, &request, ephemeral)).await?;
    chat.with_files(files.previews.iter().map(|f| f["name"].clone()).collect());
    chat.temporary |= config.history_days <= 0;
    if r.flag("temporary") {
        chat.temporary = true;
        chat.private_to = Some(tx.running.client.key().to_owned());
    }
    tx.running.begin(&chat.id, &chat.title, chat.temporary);
    if let Some(workspace) = workspace {
        chat.workspace = workspace;
    }
    chat.model = chosen.clone();
    let mut entry = json!({"role":"user","text":message,"sent":super::store::now()});
    let mut note =
        super::app_facts::background_note(&r.body["about_window"], r.flag("full_context")).await;
    if tx.running.client.phone().is_some() {
        note.push_str(FROM_PHONE);
    }
    if !note.is_empty() {
        entry["context"] = note.into();
    }
    chat.messages.push(entry);
    let help = super::app_facts::help_image(&r.body);
    // A Help request with its screenshot goes to models that may see it.
    if chosen.is_empty() && help.is_some() {
        let seeing = super::screenshots::context_models(config, true);
        if chain.iter().any(|n| seeing.contains(n)) {
            chain.retain(|n| seeing.contains(n));
        }
    }
    let mut turn = Turn::new(session.clone(), chat, tx.clone(), chain[0].clone());
    turn.buttons = r.flag("buttons");
    turn.dry = r.flag("dry_run");
    turn.walkthrough = r.flag("walkthrough");
    let at_computer = tx.running.client == Client::Computer;
    turn.cues = cues::Cues::new(
        !r.flag("ephemeral") && at_computer,
        r.flag("background"),
        config.agent.notify_after_seconds,
    );
    turn.files = files;
    if config.agent.app_context != happy_bot_core::schema::ContextPolicy::Off {
        turn.files.help_image = help;
    }
    let progress = turn.progress.clone();
    let outcome = {
        let run = turn.run(config, chain, skipped);
        tokio::pin!(run);
        let outcome = tokio::select! {
            biased;
            _ = stopping.wait_for(|stop| *stop) => None,
            _ = claim.cancel.notified() => None,
            _ = tx.running.stopping() => None,
            _ = tx.reader.closed() => None,
            result = &mut run => Some(result),
        };
        if outcome.is_none() && progress.cancel_and_drain() {
            let _ = run.await;
        }
        outcome
    };
    let mut terminal = match outcome {
        Some(result) => result.unwrap_or_else(|e| error(e, &turn.model)),
        None => turn.done("cancelled"),
    };
    if *stopping.borrow() && terminal["stop"] == "cancelled" {
        terminal["message"] = "Happy Bot stopped before the reply was complete.".into();
        terminal["incomplete"] = true.into();
    }
    if terminal["stop"] == "cancelled"
        && let Some(by) = tx.running.stopped_by()
    {
        if let Some(name) = by.phone() {
            terminal["stopped_by"] = name.into();
        }
        if by != tx.running.client {
            terminal["message"] = by
                .phone()
                .map_or("Stopped at the computer.".to_owned(), |name| {
                    format!("Stopped from {name}.")
                })
                .into();
        }
    }
    // Tools may have been interrupted between a complete model reply and the
    // last result. Make the archive a valid next request without replaying calls.
    close_pending(&mut turn.chat, turn.running_call.as_ref());
    if let Some(id) = &turn.running_call {
        terminal["unconfirmed_call_id"] = id.clone();
        terminal["message"] = UNKNOWN_OUTCOME.into();
    }
    turn.chat.record(terminal.clone());
    let reply = turn
        .chat
        .messages
        .iter()
        .rev()
        .take_while(|m| m["role"] != "user")
        .find(|m| m["role"] == "assistant")
        .and_then(|m| m["text"].as_str())
        .unwrap_or_default()
        .to_owned();
    let ui = session.settings().value.ui.clone();
    turn.cues.after(&ui, &terminal);
    let id = turn.chat.id.clone();
    let title = turn.chat.title.clone();
    let owner = session.clone();
    let saved = tokio::task::spawn_blocking(move || {
        let _claim = claim;
        owner
            .archive
            .finish(turn.chat, owner.settings().value.history_days)
    })
    .await;
    session.turns.conversations_changed();
    if !matches!(saved, Ok(Ok(()))) {
        let _ = send(
            &tx,
            &json!({"type":"notice","message":"This chat could not be saved to disk."}),
        )
        .await;
    }
    let _ = send(&tx, &terminal).await;
    if !at_computer || r.flag("background") && r.flag("notify") {
        super::phone::tell_result(&session, &tx.running, r.arg("message"), &reply, &terminal);
    }
    drop(tx);
    // A launcher refresh may have scheduled a Plasma shell restart for after the request.
    tools::after_turn();
    if !ephemeral
        && at_computer
        && !r.flag("notify")
        && terminal["stop"] == "answered"
        && config.agent.notify_after_seconds > 0
        && started.elapsed().as_secs() >= config.agent.notify_after_seconds as u64
        && !session.archive.watching(&id)
    {
        let _ = super::process::text(
            "notify-send",
            &[
                "--app-name=Happy Bot",
                "--",
                "The assistant finished",
                &title,
            ],
        )
        .await;
    }
    Ok(())
}
/// Told to the model with each request from a phone.
const FROM_PHONE: &str = "The user sent this from the Happy Bot app on their phone and may be away from this computer. They will not see windows you open or hear sound you play here, so put what they need in your reply.";
const UNKNOWN_OUTCOME: &str =
    "The operation started but its outcome is unknown. Check before retrying.";
fn close_pending(chat: &mut Chat, running: Option<&Value>) {
    let Some(index) = chat.messages.iter().rposition(|m| m["role"] != "tool") else {
        return;
    };
    if chat.messages[index]["role"] != "assistant" {
        return;
    }
    let missing = chat.messages[index]["tool_calls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| {
            !chat.messages[index + 1..]
                .iter()
                .any(|m| m["tool_call_id"] == c["id"])
        })
        .map(|c| {
            let text = if running == Some(&c["id"]) {
                UNKNOWN_OUTCOME
            } else {
                "Not run: the user cancelled."
            };
            json!({"role":"tool","text":text,"tool_call_id":c["id"]})
        })
        .collect::<Vec<_>>();
    chat.messages.extend(missing);
}
fn events(session: Arc<Session>, r: Input, running: Arc<Running>) -> mpsc::Receiver<Value> {
    let (reader, rx) = mpsc::channel(64);
    let ending = Ending(running.clone());
    let tx = Events { reader, running };
    let stopping = session.stopping.subscribe();
    let guard = crate::runtime::hold_update();
    if *stopping.borrow() || guard.is_err() {
        let event = error(super::updating(), "");
        tx.running.record(&event);
        let _ = tx.reader.try_send(event);
        return rx;
    }
    tokio::spawn(async move {
        let _guard = guard;
        let _ending = ending;
        let ephemeral = r.flag("ephemeral");
        let background = r.flag("background");
        let quiet = ephemeral || tx.running.client != Client::Computer;
        let ui = session.settings().value.ui.clone();
        let result = tokio::spawn(serve(session, r, tx.clone(), stopping))
            .await
            .unwrap_or_else(|_| {
                Err(Fault::failed(
                    "The request was interrupted. Review any actions before retrying.",
                ))
            });
        if let Err(e) = result {
            let event = error(e, "");
            cues::Cues::new(!quiet, background, 0).after(&ui, &event);
            let _ = send(&tx, &event).await;
        }
    });
    rx
}

/// An explicit KRunner Ask or a saved routine has no interactive approval UI.
/// Keep the ordinary provider and cost rules and decline every confirmation.
pub(super) async fn background(session: Arc<Session>, body: Value) -> Result<String> {
    let mut events = events(
        session.clone(),
        Input {
            method: axum::http::Method::POST,
            path: "/ask".into(),
            query: Default::default(),
            body,
        },
        Running::unlisted(),
    );
    let mut text = String::new();
    while let Some(event) = events.recv().await {
        match event["type"].as_str().unwrap_or_default() {
            "text_delta" => text.push_str(event["text"].as_str().unwrap_or_default()),
            "done" if event["incomplete"] == true => {
                text.push_str("\n\n");
                text.push_str(event["message"].as_str().unwrap_or("Incomplete reply."));
            }
            "approval_required" => {
                let _ = session.gate.resolve(&Input {
                    method: axum::http::Method::POST,
                    path: "/approve".into(),
                    query: Default::default(),
                    body: json!({"id":event["id"],"decision":"deny"}),
                });
            }
            "error" => {
                return Err(Fault::failed(
                    event["message"]
                        .as_str()
                        .unwrap_or("Request failed.")
                        .to_owned(),
                ));
            }
            _ => {}
        }
    }
    if text.trim().is_empty() {
        return Err(Fault::failed("The assistant did not provide a response."));
    }
    Ok(text)
}

/// Starts a turn whose reader comes and goes. It runs to its end, or until
/// `Running::stop`, however often the client reconnects.
pub(super) fn start(
    session: Arc<Session>,
    body: Value,
    client: Client,
    request: &str,
    id: String,
) -> Arc<Running> {
    let running = session.turns.open(id, client, request, true);
    let mut rx = events(
        session,
        Input {
            method: axum::http::Method::POST,
            path: "/ask".into(),
            query: Default::default(),
            body,
        },
        running.clone(),
    );
    tokio::spawn(async move { while rx.recv().await.is_some() {} });
    running
}

pub(super) fn ask(session: Arc<Session>, r: Input) -> Response<Body> {
    let listed = !r.flag("ephemeral") && !r.flag("background");
    let id = super::store::random_id().unwrap_or_default();
    let running = session.turns.open(id, Client::Computer, "", listed);
    let rx = events(session, r, running);
    let body = Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv()
            .await
            .map(|v| (Ok::<_, Infallible>(format!("data: {v}\n\n")), rx))
    }));
    Response::builder()
        .header("content-type", "text/event-stream; charset=utf-8")
        .header("cache-control", "no-store")
        .body(body)
        .expect("static streaming headers")
}
