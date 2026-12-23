//! Everything a phone may call. A path that is not here does not exist for a phone.
//!
//! `answer` runs for each request of an encrypted connection. It looks up the phone
//! behind the connection's key again each time, so a removal or a changed permission
//! counts from the next request on. The table in `kept` names the permission that
//! each call needs. The wire format is the phone app's link contract. `chat` carries
//! out everything about conversations, `uploads` and `saves` receive files, and `direct`
//! and `everyday` do what needs no model. Bodies are JSON, except that a file or a recording comes as
//! plain bytes (`raw`), which its owner reads under its own limit. `no_desktop` answers first for
//! a call that needs a desktop while this Happy Bot runs without one.
use super::{
    super::{
        Session, api,
        api::{Fault, Result},
        engine, platform, search, speech,
    },
    LINK_VERSION, Peer, Who, calls, chat, computer, computer_name, direct, everyday, fetch, finds,
    no_desktop, outbox,
    pairing::Stage,
    pictures, push, saves, store, uploads,
};
use axum::{
    body::Body,
    http::{HeaderValue, Method, Request, Response, StatusCode},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

const MAX_BODY: usize = 1024 * 1024;

/// One decoded request.
pub(super) struct Call {
    method: Method,
    path: String,
    query: BTreeMap<String, String>,
    pub body: Value,
}
impl Call {
    /// A call that another one leads to.
    pub fn post(body: Value) -> Self {
        Self {
            method: Method::POST,
            path: String::new(),
            query: BTreeMap::new(),
            body,
        }
    }
    /// The request, and its body when that is not JSON and still to be read.
    async fn read(request: Request<Body>) -> Result<(Self, Option<Body>)> {
        let (parts, body) = request.into_parts();
        let mut query = BTreeMap::new();
        for (key, value) in
            url::form_urlencoded::parse(parts.uri.query().unwrap_or_default().as_bytes())
        {
            query.entry(key.into_owned()).or_insert(value.into_owned());
        }
        let plain = parts
            .headers
            .get("content-type")
            .is_some_and(|v| v == "application/octet-stream");
        let mut raw = None;
        let body = if parts.method == Method::GET {
            json!({})
        } else if plain {
            raw = Some(body);
            json!({})
        } else {
            let bytes = tokio::time::timeout(
                Duration::from_secs(15),
                axum::body::to_bytes(body, MAX_BODY),
            )
            .await
            .map_err(|_| Fault::invalid("Request body timed out."))?
            .map_err(|_| Fault::invalid("Cannot read the request or it is too large."))?;
            serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| Fault::invalid("A JSON object is required."))?
        };
        let call = Self {
            method: parts.method,
            path: parts.uri.path().to_owned(),
            query,
            body,
        };
        Ok((call, raw))
    }
    pub fn flag(&self, key: &str) -> bool {
        self.body[key] == true || self.query.get(key).is_some_and(|v| v == "true")
    }
    pub fn arg(&self, key: &str) -> &str {
        self.body[key]
            .as_str()
            .or_else(|| self.query.get(key).map(String::as_str))
            .unwrap_or_default()
    }
}

pub(super) fn not_allowed(needed: &str) -> Fault {
    Fault::new(
        "not_allowed",
        format!(
            "This phone may not do that. Allow “{needed}” for it in Happy Bot's settings on the computer."
        ),
    )
}
/// Refuses a call when the phone lacks the named permission.
pub(super) fn allowed(on: bool, needed: &str) -> Result<()> {
    if on { Ok(()) } else { Err(not_allowed(needed)) }
}
fn unknown() -> Fault {
    Fault::new("unknown", "unknown endpoint")
}

pub(super) async fn answer(
    session: Arc<Session>,
    peer: Peer,
    request: Request<Body>,
) -> Response<Body> {
    let app = request
        .headers()
        .get("happy-bot-app")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .chars()
        .take(40)
        .collect::<String>();
    let path = request.uri().path();
    let result = if path.starts_with("/v1/pair/") {
        match Call::read(request).await {
            Ok((call, _)) => pair(&session, peer, &call, &app).await.map(json_reply),
            Err(e) => Err(e),
        }
    } else {
        match session.phones.who(&peer.0) {
            Who::Phone(phone) => match Call::read(request).await {
                Ok((call, raw)) => kept(session, *phone, &call, raw).await,
                Err(e) => Err(e),
            },
            Who::Trial(candidate) => match Call::read(request).await {
                Ok((call, _)) => trial(session, &candidate, &call).await.map(json_reply),
                Err(e) => Err(e),
            },
            Who::Stranger => Err(Fault::new("not_paired", "This phone is not paired.")),
        }
    };
    match result {
        Ok(response) => response,
        Err(fault) if matches!(fault.code, "not_allowed" | "not_paired" | "not_confirmed") => {
            super::super::reply(
                StatusCode::FORBIDDEN,
                json!({"ok":false,"code":fault.code,"error":fault.message}),
            )
        }
        Err(fault) => fault.response(),
    }
}
fn json_reply(value: Value) -> Response<Body> {
    super::super::reply(StatusCode::OK, value)
}

/// The calls of an unfinished pairing (link contract, "Pairing").
async fn pair(session: &Arc<Session>, peer: Peer, call: &Call, app: &str) -> Result {
    let hub = &session.phones;
    let closed = || {
        Fault::new(
            "pairing_closed",
            "This code no longer works. Show a new one on the computer.",
        )
    };
    match (call.method.as_str(), call.path.as_str()) {
        ("POST", "/v1/pair/start") => {
            let name = store::clean_name(call.arg("name"))?;
            let model = store::clean_name(call.arg("model")).unwrap_or_default();
            let mut held = super::lock(&hub.pairing);
            let commit = held
                .as_mut()
                .ok_or_else(closed)?
                .hello(peer.0, name, model)?;
            Ok(json!({"ok":true,"commit":super::Pin(commit).text(),"link":link()}))
        }
        ("POST", "/v1/pair/prove") => {
            let computer = hub.identity()?.pin;
            let nonce = {
                let mut held = super::lock(&hub.pairing);
                held.as_mut().ok_or_else(closed)?.prove(
                    &computer,
                    peer.0,
                    call.arg("nonce"),
                    call.arg("proof"),
                    call.arg("confirm_key"),
                )
            };
            // A wrong code may have closed the pairing: tell the Settings page.
            hub.changed();
            Ok(json!({"ok":true,"nonce":super::Pin(nonce?).text(),"computer":computer_name()}))
        }
        ("GET", "/v1/pair/wait") => {
            let mut changes = hub.changes();
            let end = tokio::time::Instant::now() + Duration::from_secs(25);
            loop {
                changes.borrow_and_update();
                let state = match super::lock(&hub.pairing).as_ref() {
                    Some(p) if p.expired() => "expired",
                    Some(p) => match &p.stage {
                        Stage::Waiting(c) if c.pin == peer.0 => "waiting",
                        Stage::Trial(c, _) if c.pin == peer.0 => "accepted",
                        Stage::Declined(pin) if *pin == peer.0 => "declined",
                        _ => "expired",
                    },
                    None => "expired",
                };
                if state != "waiting"
                    || tokio::time::timeout_at(end, changes.changed())
                        .await
                        .is_err()
                {
                    return Ok(json!({"ok":true,"state":state}));
                }
            }
        }
        ("POST", "/v1/pair/keep") => {
            let phone = hub.keep(&peer.0, app, saves::usual(session))?;
            let port = hub.book()?.port;
            Ok(
                json!({"ok":true,"phone_id":phone.id,"computer":computer_name(),
                "addresses":super::addresses().await,"port":port,
                "permissions":phone.permissions.names()}),
            )
        }
        _ => Err(unknown()),
    }
}

/// The two reads of a phone that is testing its pairing.
async fn trial(
    session: Arc<Session>,
    candidate: &super::pairing::Candidate,
    call: &Call,
) -> Result {
    match (call.method.as_str(), call.path.as_str()) {
        ("GET", "/v1/status") => {
            status(&session, &candidate.name, candidate.permissions.names()).await
        }
        ("GET", "/v1/search") => files(session, call).await,
        _ => Err(unknown()),
    }
}

/// The calls of a paired phone, with the permission that each one needs.
async fn kept(
    session: Arc<Session>,
    phone: store::Phone,
    call: &Call,
    raw: Option<Body>,
) -> Result<Response<Body>> {
    let path = call.path.strip_prefix("/v1/").ok_or_else(unknown)?;
    let parts: Vec<&str> = path.split('/').collect();
    let may = phone.permissions;
    let chat_allowed = || allowed(may.chat, "Chat");
    let change_allowed = || allowed(may.approve, "Approve changes");
    let tools_allowed = || allowed(may.tools, "Let the assistant use tools on this phone");
    let bytes = || raw.ok_or_else(|| Fault::invalid("Send the bytes as application/octet-stream."));
    no_desktop::refuse(call.method.as_str(), &parts)?;
    // An update waits for changes that have begun. A turn holds its own guard, also while
    // it waits for a call that this phone carries out.
    let _change = if call.method == Method::POST
        && !matches!(parts[0], "ask" | "approvals" | "turns" | "calls")
    {
        Some(crate::runtime::hold_update().map_err(|_| super::super::updating())?)
    } else {
        None
    };
    let value = match (call.method.as_str(), parts.as_slice()) {
        ("GET", ["status"]) => own_status(&session, &phone).await?,
        ("GET", ["search"]) => {
            // A phone hears of a command only when it may run it.
            let command = if may.approve {
                everyday::suggestion(&session, call.arg("q"))
            } else {
                Value::Null
            };
            let mut found = match files(session, call).await {
                Err(_) if !command.is_null() => json!({"ok":true,"hits":[]}),
                other => other?,
            };
            found["command"] = command;
            found
        }
        ("GET", ["feed"]) => return Ok(chat::feed(session, &phone, call)),
        ("POST", ["unpair"]) => {
            *super::lock(&session.phones.leaving) = Some(phone.pin);
            super::remove(&session, &phone.id)?;
            api::ok()
        }
        ("POST", ["ask"]) => {
            chat_allowed()?;
            chat::ask(&session, &phone, call).await?
        }
        ("GET", ["turns"]) => {
            chat_allowed()?;
            chat::turns(&session, &phone)
        }
        ("GET", ["turns", id, "events"]) => {
            chat_allowed()?;
            return chat::events(&session, &phone, id, call.arg("after"));
        }
        ("POST", ["turns", id, "stop"]) => {
            chat_allowed()?;
            chat::stop(&session, &phone, id)?
        }
        ("GET", ["approvals"]) => {
            chat_allowed()?;
            json!({"ok":true,"approvals":chat::approvals(&session, &phone)})
        }
        ("POST", ["approvals", id]) => chat::answer(&session, &phone, id, call)?,
        (_, ["conversations", rest @ ..]) => {
            chat_allowed()?;
            chat::conversations(&session, &phone, &call.method, rest, call).await?
        }
        ("POST", ["models", "restart"]) => {
            change_allowed()?;
            let path = "/models/local-engine/restart";
            engine::route(&session, &super::input(path, json!({}))).await?
        }
        ("GET", ["context"]) => {
            chat_allowed()?;
            chat::meter(&session, call).await?
        }
        ("POST", ["uploads"]) => {
            chat_allowed()?;
            uploads::begin(&phone, &call.body).await?
        }
        ("POST", ["uploads", id, "cancel"]) => {
            chat_allowed()?;
            uploads::cancel(&phone, id)?
        }
        ("POST", ["uploads", id, "text"]) => {
            chat_allowed()?;
            uploads::text(&phone, id).await?
        }
        ("POST", ["uploads", id, "save"]) => {
            change_allowed()?;
            saves::save(&session, &phone, id, call).await?
        }
        ("PUT", ["uploads", id]) => {
            chat_allowed()?;
            uploads::append(&phone, id, call.arg("at"), bytes()?).await?
        }
        ("GET", ["folders"]) => saves::folders(&phone),
        // Both look only into the folders that this phone may read.
        ("GET", ["files"]) => fetch::list(&phone, call).await?,
        ("POST", ["downloads"]) => fetch::prepare(&phone, call).await?,
        ("GET", ["downloads", id, "bytes"]) => {
            return fetch::bytes(&phone, id, call.arg("at")).await;
        }
        ("POST", ["voice", "text"]) => {
            chat_allowed()?;
            direct::heard(&session, bytes()?).await?
        }
        ("POST", ["voice", "speak"]) => {
            chat_allowed()?;
            let part = call.body["part"].as_u64().unwrap_or(0) as usize;
            let (sound, count) = speech::remote::say(&session, call.arg("text"), part).await?;
            let mut reply = bytes_reply(sound, "audio/wav");
            reply
                .headers_mut()
                .insert("happy-bot-parts", HeaderValue::from(count));
            return Ok(reply);
        }
        ("POST", ["rewrite"]) => {
            chat_allowed()?;
            direct::rewritten(&session, call).await?
        }
        ("POST", ["notes"]) => {
            change_allowed()?;
            direct::add(&session, &phone, call, "add_note").await?
        }
        ("POST", ["tasks"]) => {
            change_allowed()?;
            direct::add(&session, &phone, call, "add_todo").await?
        }
        ("GET", ["tasks"]) => everyday::tasks(&session).await?,
        ("POST", ["tasks", id]) => {
            change_allowed()?;
            everyday::change_task(&session, &phone, id, call).await?
        }
        ("GET", ["notes"]) => everyday::notes(&session, call).await?,
        ("GET", ["reminders"]) => everyday::reminders()?,
        ("POST", ["reminders"]) => {
            change_allowed()?;
            everyday::remind(&session, &phone, call).await?
        }
        ("POST", ["reminders", id, "cancel"]) => {
            change_allowed()?;
            everyday::forget_reminder(&session, &phone, id, call).await?
        }
        ("POST", ["commands"]) => {
            change_allowed()?;
            everyday::command(&session, &phone, call).await?
        }
        ("GET", ["quick"]) => super::super::controls::view().await,
        ("POST", ["quick"]) => {
            change_allowed()?;
            everyday::quick(&session, &phone, call).await?
        }
        ("POST", ["open"]) => {
            change_allowed()?;
            finds::open(&session, &phone, call).await?
        }
        ("GET", ["outbox"]) => {
            json!({"ok":true,"items":outbox::view(&session.phones.waiting(&phone.id))})
        }
        ("POST", ["outbox", "done"]) => {
            session.phones.done(&phone.id, &call.body["ids"])?;
            api::ok()
        }
        ("POST", ["tools"]) => calls::offer(&session.phones, &phone, call)?,
        ("GET", ["calls"]) => calls::list(&session.phones, &phone),
        ("POST", ["calls", id, "begin"]) => {
            tools_allowed()?;
            calls::begin(&session.phones, &phone, id, call)?
        }
        ("POST", ["calls", id]) => {
            tools_allowed()?;
            calls::finish(&session.phones, &phone, id, call)?
        }
        ("GET", ["notify", "key"]) => json!({"ok":true,"key":push::public_key()?}),
        ("POST", ["notify"]) => {
            push::subscribe(&session.phones, &phone.id, &call.body)?;
            api::ok()
        }
        ("GET", ["pictures", reference]) => {
            let small = call.arg("size") == "small";
            let (bytes, kind) = pictures::read(&phone, reference, small).await?;
            return Ok(bytes_reply(bytes, kind));
        }
        ("GET", ["find", "photos", id]) => {
            let (bytes, kind) = finds::photo(&session, &phone, id).await?;
            return Ok(bytes_reply(bytes, kind));
        }
        (method, parts) => computer::answer(&session, &phone, method, parts, call).await?,
    };
    Ok(json_reply(value))
}
fn bytes_reply(bytes: Vec<u8>, kind: &str) -> Response<Body> {
    Response::builder()
        .header("content-type", kind)
        .header("content-length", bytes.len())
        .header("cache-control", "no-store")
        .body(Body::from(bytes))
        .expect("static picture headers")
}

fn link() -> Value {
    json!({"version":LINK_VERSION,"min":LINK_VERSION,"features":["search","chat","notify","uploads","voice","direct","lists","quick","away","files","computer","tools","handover","once"]})
}

/// The status of a paired phone, with its ways to come back from outside the home network.
pub(super) async fn own_status(session: &Session, phone: &store::Phone) -> Result {
    let mut now = status(session, &phone.name, phone.permissions.names()).await?;
    now["away"] = super::away::for_phone(&session.phones, &phone.pin);
    Ok(now)
}
/// What the phone's status line shows. No path, address, key or user name.
pub(super) async fn status(session: &Session, phone: &str, permissions: Vec<&str>) -> Result {
    let (state, ui, setup, models) = match &session.settings {
        Err(_) => ("recovery", Value::Null, json!({}), Value::Null),
        Ok(_) => {
            let settings = session.settings();
            let c = &settings.value;
            let busy = session.stopping.receiver_count() > 0;
            let (hears, speaks) = speech::remote::abilities(c);
            (
                if busy { "busy" } else { "idle" },
                json!({"robot_mascot":c.ui.robot_mascot,"robot_style":c.ui.robot_style}),
                json!({"model":!c.models.is_empty(),"file_search":c.roles.contains_key("file_search"),
                    "history":c.history_days > 0,"hear":hears,"speak":speaks,
                    "read_pictures":platform::files::program("tesseract").is_some()}),
                models(session)?,
            )
        }
    };
    Ok(
        json!({"ok":true,"link":link(),"version":env!("CARGO_PKG_VERSION"),
        "computer":computer_name(),"state":state,"phone":phone,"permissions":permissions,
        "look":ui,"setup":setup,"models":models,"desktop":!super::super::always_on::on()}),
    )
}
/// The models in the person's order, as the desktop's picker shows them. No address,
/// key or cost.
fn models(session: &Session) -> Result {
    let settings = session.settings();
    let costs = if settings.needs_accounting() {
        super::super::platform::monthly_costs()
    } else {
        happy_bot_core::MonthlyCosts::empty()
    };
    let health = serde_json::to_value(settings.health(session.state.clone(), &costs))
        .map_err(|_| super::files::storage())?;
    Ok(health["models"].clone())
}

/// Names from the configured file index. Never contacts a model.
async fn files(session: Arc<Session>, call: &Call) -> Result {
    let text = happy_bot_core::search::query(call.arg("q"));
    let limit = call
        .arg("limit")
        .parse()
        .unwrap_or(12)
        .clamp(1, happy_bot_core::search::MAX_HITS);
    if session.settings.is_err() {
        return Err(Fault::new(
            "recovery",
            "Happy Bot's settings need attention on the computer.",
        ));
    }
    let hits = search::files(session, text.clone(), limit).await?;
    Ok(json!({"ok":true,"query":text,"hits":hits}))
}
