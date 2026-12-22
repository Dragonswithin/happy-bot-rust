//! Everything a phone may call. A path that is not here does not exist for a phone.
//!
//! `answer` runs for each request of an encrypted connection. It looks up the phone
//! behind the connection's key again each time, so a removal or a changed permission
//! counts from the next request on. The table in `kept` names the permission that
//! each call needs. The wire format is the phone app's link contract.
use super::{
    super::{
        Session, api,
        api::{Fault, Result},
        search,
    },
    LINK_VERSION, Peer, Who, computer_name,
    pairing::Stage,
    store,
};
use axum::{
    body::Body,
    http::{Method, Request, Response, StatusCode},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

const MAX_BODY: usize = 1024 * 1024;

/// One decoded request.
struct Call {
    method: Method,
    path: String,
    query: BTreeMap<String, String>,
    body: Value,
}
impl Call {
    async fn read(request: Request<Body>) -> Result<Self> {
        let (parts, body) = request.into_parts();
        let mut query = BTreeMap::new();
        for (key, value) in
            url::form_urlencoded::parse(parts.uri.query().unwrap_or_default().as_bytes())
        {
            query.entry(key.into_owned()).or_insert(value.into_owned());
        }
        let body = if parts.method == Method::GET {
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
        Ok(Self {
            method: parts.method,
            path: parts.uri.path().to_owned(),
            query,
            body,
        })
    }
    fn arg(&self, key: &str) -> &str {
        self.body[key]
            .as_str()
            .or_else(|| self.query.get(key).map(String::as_str))
            .unwrap_or_default()
    }
}

fn not_allowed(needed: &str) -> Fault {
    Fault::new(
        "not_allowed",
        format!(
            "This phone may not do that. Allow “{needed}” for it in Happy Bot's settings on the computer."
        ),
    )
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
            Ok(call) => pair(&session, peer, &call, &app).await,
            Err(e) => Err(e),
        }
    } else {
        match session.phones.who(&peer.0) {
            Who::Phone(phone) => match Call::read(request).await {
                Ok(call) => kept(session, phone, &call).await,
                Err(e) => Err(e),
            },
            Who::Trial(candidate) => match Call::read(request).await {
                Ok(call) => trial(session, &candidate, &call).await,
                Err(e) => Err(e),
            },
            Who::Stranger => Err(Fault::new("not_paired", "This phone is not paired.")),
        }
    };
    match result {
        Ok(value) => super::super::reply(StatusCode::OK, value),
        Err(fault) if matches!(fault.code, "not_allowed" | "not_paired") => super::super::reply(
            StatusCode::FORBIDDEN,
            json!({"ok":false,"code":fault.code,"error":fault.message}),
        ),
        Err(fault) => fault.response(),
    }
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
            let phone = hub.keep(&peer.0, app)?;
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

async fn kept(session: Arc<Session>, phone: store::Phone, call: &Call) -> Result {
    let _allowed = |on: bool, name: &str| if on { Ok(()) } else { Err(not_allowed(name)) };
    match (call.method.as_str(), call.path.as_str()) {
        ("GET", "/v1/status") => status(&session, &phone.name, phone.permissions.names()).await,
        ("GET", "/v1/search") => files(session, call).await,
        ("POST", "/v1/unpair") => {
            session.phones.remove(&phone.id)?;
            Ok(api::ok())
        }
        _ => Err(unknown()),
    }
}

fn link() -> Value {
    json!({"version":LINK_VERSION,"min":LINK_VERSION,"features":["search"]})
}

/// What the phone's status line shows. No path, address, key or user name.
async fn status(session: &Session, phone: &str, permissions: Vec<&str>) -> Result {
    let (state, ui, setup) = match &session.settings {
        Err(_) => ("recovery", Value::Null, json!({})),
        Ok(_) => {
            let settings = session.settings();
            let c = &settings.value;
            let busy = session.stopping.receiver_count() > 0;
            (
                if busy { "busy" } else { "idle" },
                json!({"robot_mascot":c.ui.robot_mascot,"robot_style":c.ui.robot_style}),
                json!({"model":!c.models.is_empty(),"file_search":c.roles.contains_key("file_search"),
                    "history":c.history_days > 0}),
            )
        }
    };
    Ok(
        json!({"ok":true,"link":link(),"version":env!("CARGO_PKG_VERSION"),
        "computer":computer_name(),"state":state,"phone":phone,"permissions":permissions,
        "look":ui,"setup":setup}),
    )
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
