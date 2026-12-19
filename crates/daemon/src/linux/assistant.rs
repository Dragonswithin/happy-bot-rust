//! Each explicit ask owns a bounded event queue. Closing the client, cancelling a
//! chat or clearing its history interrupts provider I/O and pending approvals.
//! A request opened from an application stores the `app_facts` background note
//! on the user's message and carries the chosen Help screenshot for one turn.
use super::{
    Session, accounting,
    api::{self, Fault, Input, Result},
    attachments::{self, Files},
    context,
    history::Chat,
    provider::{self, Usage},
    tools,
};
use axum::{body::Body, http::Response};
use happy_bot_core::schema::{Config, Model};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    convert::Infallible,
    sync::Arc,
    time::Instant,
};
use tokio::sync::mpsc;

/// A request is cut to this many characters (`ask_stream.MAX_MESSAGE_CHARS`).
const MAX_MESSAGE_CHARS: usize = 20000;
/// Put before a dry run's request; only look-up tools are offered.
const DRY_RUN_PREFIX: &str = "Dry run: do not change anything (only look-up tools are available). Look up what you need, then list exactly the steps you would take for this request, one per line:\n";
type Events = mpsc::Sender<Value>;
async fn send(tx: &Events, event: &Value) -> Result<()> {
    tx.send(event.clone())
        .await
        .map_err(|_| Fault::new("cancelled", "The client disconnected."))
}
fn error(e: Fault, name: &str) -> Value {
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
    pub repeats: BTreeMap<String, usize>,
    pub completed: BTreeSet<String>,
    pub answered: bool,
    usage: Usage,
    requests: usize,
    cost: f64,
    charges: Vec<Value>,
}
pub(super) enum Next {
    Continue,
    Finish(&'static str),
    Delegate(String),
}
fn eligible(name: &str, m: &Model, c: &Config, vision: bool) -> Result<()> {
    if c.agent.local_only && !m.private() {
        return Err(Fault::new(
            "local_only",
            "Hosted models are turned off by Local Only.",
        ));
    }
    if vision && !m.vision {
        return Err(Fault::new(
            "attachment",
            "Choose a model with vision or remove the image.",
        ));
    }
    accounting::check(name, m)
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
            completed: Default::default(),
            answered: false,
            usage: Usage::default(),
            requests: 0,
            cost: 0.,
            charges: vec![],
        }
    }
    pub(super) fn external(session: Arc<Session>) -> Result<Self> {
        let (tx, _) = mpsc::channel(1);
        Ok(Self::new(
            session,
            Chat::new("Connected program")?,
            tx,
            String::new(),
        ))
    }

    pub async fn emit(&mut self, event: Value) -> Result<()> {
        if event["type"] == "text_delta" {
            self.answered = true;
        }
        self.chat.record(event.clone());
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
    async fn request(&mut self, m: &Model, specs: &[Value]) -> Result<Vec<Value>> {
        let name = self.model.clone();
        let c = &self.session.settings().value;
        if !c.models.get(&name).is_some_and(|current| {
            m.base_url == current.base_url
                && m.model == current.model
                && m.provider == current.provider
                && m.own_server == current.own_server
        }) {
            return Err(Fault::new(
                "conflict",
                "Model settings changed during this request. Please try again.",
            ));
        }
        eligible(&name, &c.models[&name], c, !self.files.images.is_empty())?;
        let more = context::Additions {
            walkthrough: self.walkthrough,
            router: self.router,
            handoff: self
                .delegated_from
                .as_deref()
                .map(|from| (name.as_str(), from)),
        };
        let (messages, mut meter) = context::prepare(
            &self.session,
            Some(&self.chat),
            m,
            specs,
            &self.files,
            &more,
        )?;
        meter["model"] = name.clone().into();
        self.emit(meter).await?;
        let response = provider::complete(m, &messages, specs, self).await?;
        self.requests += 1;
        self.usage += response.usage;
        let usage = response.usage;
        let alias = name.clone();
        let model = m.clone();
        let recorded =
            api::blocking(move || Ok(json!(accounting::record(&alias, &model, usage)?))).await;
        let cost = match recorded {
            Ok(n) => n.as_f64().unwrap_or_default(),
            Err(_) if !m.priced() => {
                self.emit(json!({"type":"notice","message":"Could not save token usage."}))
                    .await?;
                0.
            }
            Err(e) => return Err(e),
        };
        self.cost += cost;
        self.charges
            .push(json!({"model":name,"model_id":m.model,"cost":cost,"usage":usage}));
        let calls = response.message["tool_calls"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        self.chat.messages.push(response.message);
        if response.truncated {
            self.emit(
                json!({"type":"notice","message":"The reply reached this model’s output limit."}),
            )
            .await?;
        }
        Ok(calls)
    }
    async fn run(&mut self, mut chain: Vec<String>, skipped: Vec<String>) -> Result<Value> {
        let settings = self.session.settings();
        let config = &settings.value;
        self.connected = tools::Connected::load(&self.session, self.dry).await;
        let mut attempts = 0;
        let mut private_turn = self.chat.model.is_empty()
            && config
                .ranked()
                .first()
                .is_some_and(|name| config.models[*name].private());
        while !chain.is_empty() {
            let name = chain.remove(0);
            self.model = name.clone();
            let m = &config.models[&name];
            let router = m.chat_router && self.chat.model.is_empty() && !chain.is_empty();
            let candidates = if router { &chain[..] } else { &[] };
            self.router = router;
            let mut specs = tools::registry(config, m, self.buttons, self.dry, candidates);
            self.connected.extend(&mut specs);
            if attempts == 0 {
                self.emit(json!({"type":"start","conversation_id":self.chat.id,"title":self.chat.title,"created":self.chat.created,"model":name,"tools":specs.iter().map(|s|&s["name"]).collect::<Vec<_>>(),"warnings":self.connected.warnings})).await?;
                for reason in &skipped {
                    self.emit(json!({"type":"notice","message":reason})).await?;
                }
            }
            // A timeout, capability mismatch or routing tool must not silently
            // move a private transcript or its attachments to a hosted model.
            if private_turn && !m.private() {
                let request = json!({"name":"switch_to_hosted_model","id":super::store::random_id()?,
                    "arguments":{"model":name,"attachments":self.files.previews.len()}});
                let detail = format!(
                    "Send this conversation and its attachments to {name}, a hosted model? Usage charges may apply."
                );
                super::permissions::check(self, &request, "change", &detail, true).await?;
            }
            private_turn = m.private();
            attempts += 1;
            let mut step = 0;
            let reason = loop {
                if step >= config.agent.max_steps {
                    self.chat.messages.push(json!({"role":"user","text":"The action limit has been reached. Summarize what was done and what remains. Do not request more tools."}));
                    self.request(m, &[]).await?;
                    return Ok(self.done("step_limit"));
                }
                let before = self.answered;
                let calls = match self.request(m, &specs).await {
                    Ok(calls) => calls,
                    Err(e)
                        if !chain.is_empty()
                            && step == 0
                            && !self.answered
                            && !before
                            && matches!(
                                e.code,
                                "timeout" | "unavailable" | "provider" | "failed" | "budget"
                            ) =>
                    {
                        self.delegated_from = None;
                        break format!("{name} did not answer. {}", e.message);
                    }
                    Err(e) => return Err(e),
                };
                step += 1;
                if calls.is_empty() {
                    return Ok(self.done("answered"));
                }
                match tools::dispatch(self, &specs, &calls).await? {
                    Next::Finish(stop) => return Ok(self.done(stop)),
                    Next::Delegate(target) => {
                        chain.sort_by_key(|n| n != &target);
                        self.delegated_from = Some(name.clone());
                        break format!("{name} delegated this request.");
                    }
                    Next::Continue => (),
                }
                if m.hand_over_long && step >= 4 && !chain.is_empty() && !router {
                    self.delegated_from = None;
                    break format!("{name} handed this request on after {step} steps.");
                }
            };
            self.emit(json!({"type":"notice","next_model":chain[0],"message":format!("{} {} will continue.",reason,chain[0])})).await?;
        }
        Err(Fault::new("not_configured", "Choose a model in Setup."))
    }
}

fn available(c: &Config, chosen: &str, vision: bool) -> Result<(Vec<String>, Vec<String>)> {
    let names = if chosen.is_empty() {
        c.ranked()
    } else {
        vec![chosen]
    };
    let mut chain = vec![];
    let mut skipped = vec![];
    let mut issue = Fault::new("not_configured", "No AI model is set up yet.");
    for name in names {
        let m = c
            .models
            .get(name)
            .ok_or_else(|| Fault::invalid("Choose an AI from your configured models."))?;
        match eligible(name, m, c, vision) {
            Ok(()) => chain.push(name.to_owned()),
            Err(e) => {
                skipped.push(format!("Skipped {name}. {}", e.message));
                issue = e;
            }
        }
    }
    if chain.is_empty() {
        return Err(issue);
    }
    Ok((chain, skipped))
}
async fn serve(session: Arc<Session>, r: Input, tx: Events) -> Result<()> {
    let started = Instant::now();
    let mut message = r
        .arg("message")
        .trim()
        .chars()
        .take(MAX_MESSAGE_CHARS)
        .collect::<String>();
    if message.is_empty() {
        return Err(Fault::invalid("message is required"));
    }
    if r.flag("dry_run") {
        message = format!("{DRY_RUN_PREFIX}{message}")
            .chars()
            .take(MAX_MESSAGE_CHARS)
            .collect();
    }
    let config = &session.settings().value;
    let workspace = if let Some(path) = r.body.get("workspace") {
        if config
            .agent
            .disabled_tool_groups
            .iter()
            .any(|g| g == "files")
        {
            return Err(Fault::denied(
                "Project folders are disabled with file tools.",
            ));
        }
        Some(tools::workspace(path.as_str().unwrap_or_default())?)
    } else {
        None
    };
    let files = if let Some(paths) = r.body.get("attachments") {
        attachments::load(&session, paths).await?
    } else {
        Files::default()
    };
    if !files.matches(&r.body["attachment_digests"]) {
        return Err(Fault::new(
            "attachment",
            "An attachment changed after preview. Remove it and attach it again.",
        ));
    }
    let chosen = r.arg("model").to_owned();
    let (chain, skipped) = available(config, &chosen, !files.images.is_empty())?;
    let owner = session.clone();
    let id = r.arg("conversation_id").to_owned();
    let ephemeral = r.flag("ephemeral");
    let request = message.clone();
    let (mut chat, cancel) =
        api::blocking(move || owner.archive.claim(&id, &request, ephemeral)).await?;
    if let Some(workspace) = workspace {
        chat.workspace = workspace;
    }
    chat.model = chosen;
    let mut entry = json!({"role":"user","text":message,"sent":super::store::now()});
    let note =
        super::app_facts::background_note(&r.body["about_window"], r.flag("full_context")).await;
    if !note.is_empty() {
        entry["context"] = note.into();
    }
    chat.messages.push(entry);
    let mut turn = Turn::new(session.clone(), chat, tx.clone(), chain[0].clone());
    turn.buttons = r.flag("buttons");
    turn.dry = r.flag("dry_run");
    turn.walkthrough = r.flag("walkthrough");
    turn.files = files;
    if config.agent.app_context != happy_bot_core::schema::ContextPolicy::Off {
        turn.files.help_image = super::app_facts::help_image(&r.body);
    }
    let terminal = tokio::select! {
        biased;
        _=cancel.notified()=>turn.done("cancelled"),
        _=tx.closed()=>turn.done("cancelled"),
        output=turn.run(chain,skipped)=>output.unwrap_or_else(|e|error(e,&turn.model))
    };
    // Tools may have been interrupted between a complete model reply and the
    // last result. Make the archive a valid next request without replaying calls.
    close_pending(&mut turn.chat);
    turn.chat.record(terminal.clone());
    let id = turn.chat.id.clone();
    let title = turn.chat.title.clone();
    let owner = session.clone();
    let saved = api::blocking(move || {
        owner
            .archive
            .finish(turn.chat, owner.settings().value.history_days)
    })
    .await;
    if saved.is_err() {
        let _ = send(
            &tx,
            &json!({"type":"notice","message":"This chat could not be saved to disk."}),
        )
        .await;
    }
    let _ = send(&tx, &terminal).await;
    drop(tx);
    drop(turn.tx);
    // A launcher refresh may have scheduled a Plasma shell restart for after the request.
    tools::after_turn();
    if !ephemeral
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
fn close_pending(chat: &mut Chat) {
    let Some(index) = chat.messages.iter().rposition(|m| m["role"] != "tool") else {
        return;
    };
    if chat.messages[index]["role"] != "assistant" {
        return;
    }
    let missing=chat.messages[index]["tool_calls"].as_array().into_iter().flatten().filter(|c|!chat.messages[index+1..].iter().any(|m|m["tool_call_id"]==c["id"])).map(|c|json!({"role":"tool","text":"Interrupted. Check the state before trying again.","tool_call_id":c["id"]})).collect::<Vec<_>>();
    chat.messages.extend(missing);
}
fn events(session: Arc<Session>, r: Input) -> mpsc::Receiver<Value> {
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        if let Err(e) = serve(session, r, tx.clone()).await {
            let _ = send(&tx, &error(e, "")).await;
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
    );
    let mut text = String::new();
    while let Some(event) = events.recv().await {
        match event["type"].as_str().unwrap_or_default() {
            "text_delta" => text.push_str(event["text"].as_str().unwrap_or_default()),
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

pub(super) fn ask(session: Arc<Session>, r: Input) -> Response<Body> {
    let rx = events(session, r);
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
