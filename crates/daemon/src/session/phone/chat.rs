//! Chat from a phone: asking, following turns, approvals and saved conversations.
//!
//! A phone's turn does not belong to its connection. `ask` registers the turn, answers
//! with its id and lets it run (`assistant::start`); `events` replays it from any
//! point. Every request carries the phone's own id for it, which `ledger` keeps, so a
//! request that is sent again after a lost reply never runs twice. The rules for who may
//! approve what are in docs/PHONE.md. A chat that the phone held by itself goes to
//! `handover`.
use super::{
    super::{
        Session,
        api::{self, Fault, Result},
        assistant, context, desktop, history,
        turns::{Client, Next, Running},
    },
    confirm, direct, fetch, handover, input, ledger, pictures,
    routes::{Call, allowed, not_allowed},
    store::Phone,
    uploads, window,
};
use axum::{
    body::Body,
    http::{Method, Response},
};
use serde_json::{Value, json};
use std::{convert::Infallible, path::Path, sync::Arc, time::Duration};
use tokio::sync::watch;

/// A comment line this often keeps a quiet stream alive and shows a dead one.
const HEARTBEAT: Duration = Duration::from_secs(15);

pub(super) fn client(phone: &Phone) -> Client {
    Client::Phone {
        id: phone.id.clone(),
        name: phone.name.clone(),
    }
}
fn turn(session: &Session, id: &str, client: &Client) -> Result<Arc<Running>> {
    session
        .turns
        .get(id, client)
        .ok_or_else(|| Fault::missing("That reply is no longer kept. Open the conversation."))
}

/// `POST /v1/ask`. Answers as soon as the conversation is known, and before that only
/// when reading the request already failed or takes long.
pub(super) async fn ask(session: &Arc<Session>, phone: &Phone, call: &Call) -> Result {
    let request = call.arg("request_id");
    if !history::valid_id(request) {
        return Err(Fault::invalid("Give the request an id of 4 to 64 letters."));
    }
    let message = call.arg("message");
    if message.trim().is_empty() {
        return Err(Fault::invalid("message is required"));
    }
    let client = client(phone);
    let hub = &session.phones;
    // One at a time, so that the same request on two connections is found here.
    let order = hub.asking.lock().await;
    if let Some(known) = ledger::find(&phone.id, request)? {
        drop(order);
        return Ok(match session.turns.get(&known.turn, &client) {
            Some(turn) => accepted(&turn),
            // It ran, but this service has restarted or forgotten the turn since.
            None => {
                json!({"ok":true,"turn":known.turn,"conversation_id":known.conversation,"gone":true})
            }
        });
    }
    // Refuse before the request counts as used: the phone sends it again later.
    let mut sums = match call.body.get("uploads") {
        Some(ids) => uploads::checked(phone, ids)?,
        None => vec![],
    };
    let (files, more) = fetch::chosen(phone, &call.body["files"], sums.len()).await?;
    sums.extend(more);
    let project = match call.arg("project") {
        "" => None,
        raw => Some(fetch::readable(phone, Path::new(raw))?),
    };
    session.archive.free(call.arg("conversation_id"))?;
    drop(crate::runtime::hold_update().map_err(|_| super::super::updating())?);
    let id = super::files::random_id()?;
    let mut body = json!({"message":message,"buttons":true,
        "conversation_id":call.arg("conversation_id"),"model":call.arg("model"),
        "temporary":call.flag("temporary"),"dry_run":call.flag("dry_run"),"ask_first":call.flag("ask_first"),
        "uploads":call.body["uploads"],"computer_files":files,"attachment_digests":sums});
    if let Some(folder) = project {
        body["workspace"] = json!(folder);
    }
    window::about(phone, call.arg("window"), &mut body)?;
    ledger::add(&phone.id, request, &id)?;
    let running = assistant::start(session.clone(), body, client, request, id);
    drop(order);
    let mut progress = running.progress();
    let _ = tokio::time::timeout(
        Duration::from_secs(8),
        progress.wait_for(|_| !running.conversation().is_empty() || running.ended()),
    )
    .await;
    // Kept so that a phone which returns after a restart finds the conversation.
    if !running.temporary() {
        let _ = ledger::note(&running.id, &running.conversation());
    }
    Ok(accepted(&running))
}
fn accepted(turn: &Running) -> Value {
    json!({"ok":true,"turn":turn.id,"conversation_id":turn.conversation(),"title":turn.title()})
}

/// `GET /v1/turns/ID/events?after=N`.
pub(super) fn events(
    session: &Arc<Session>,
    phone: &Phone,
    id: &str,
    after: &str,
) -> Result<Response<Body>> {
    let turn = turn(session, id, &client(phone))?;
    let after = if after.is_empty() {
        0
    } else {
        after
            .parse()
            .map_err(|_| Fault::invalid("after is a number."))?
    };
    let progress = turn.progress();
    let phone = phone.clone();
    Ok(stream(futures_util::stream::unfold(
        (turn, progress, after),
        move |(turn, mut progress, mut cursor)| {
            let phone = phone.clone();
            async move {
                loop {
                    progress.borrow_and_update();
                    let text = match turn.after(cursor) {
                        Next::End => return None,
                        Next::Gap(n) => {
                            cursor = n;
                            format!("id: {n}\ndata: {{\"type\":\"gap\"}}\n\n")
                        }
                        Next::Events(list) => {
                            cursor = list.last().map_or(cursor, |(n, _)| *n);
                            list.iter()
                                .map(|(n, event)| {
                                    format!("id: {n}\ndata: {}\n\n", view(event, &phone))
                                })
                                .collect()
                        }
                    };
                    if !text.is_empty() {
                        return Some((text, (turn, progress, cursor)));
                    }
                    match tokio::time::timeout(HEARTBEAT, progress.changed()).await {
                        Ok(Ok(())) => {}
                        Ok(Err(_)) => return None,
                        Err(_) => return Some((": here\n\n".into(), (turn, progress, cursor))),
                    }
                }
            }
        },
    )))
}
fn stream(parts: impl futures_util::Stream<Item = String> + Send + 'static) -> Response<Body> {
    use futures_util::StreamExt;
    Response::builder()
        .header("content-type", "text/event-stream; charset=utf-8")
        .header("cache-control", "no-store")
        .body(Body::from_stream(parts.map(Ok::<_, Infallible>)))
        .expect("static streaming headers")
}
/// An event as a phone gets it: pictures and files by reference, and no list of every tool.
pub(super) fn view(event: &Value, phone: &Phone) -> Value {
    let mut event = event.clone();
    if event["type"] == "start"
        && let Some(fields) = event.as_object_mut()
    {
        fields.remove("tools");
    }
    if event["card"].is_object() {
        pictures::replace(&mut event["card"], &phone.id);
    }
    fetch::offered(&mut event, phone);
    event
}

pub(super) fn turns(session: &Session, phone: &Phone) -> Value {
    let client = client(phone);
    let list: Vec<_> = session
        .turns
        .list(&client)
        .iter()
        .map(|t| t.summary())
        .collect();
    json!({"ok":true,"turns":list,"approvals":approvals(session, phone)})
}
pub(super) fn stop(session: &Session, phone: &Phone, id: &str) -> Result {
    let client = client(phone);
    let turn = turn(session, id, &client)?;
    turn.stop(client);
    Ok(api::ok())
}

/// The approvals that wait, each saying whether this phone may answer it.
pub(super) fn approvals(session: &Session, phone: &Phone) -> Vec<Value> {
    session
        .gate
        .open(&client(phone))
        .into_iter()
        .map(|(mut event, turn)| {
            event["turn"] = turn.id.clone().into();
            event["conversation_id"] = turn.conversation().into();
            event["title"] = turn.title().into();
            event["asked_by"] = turn.client.phone().into();
            // A grant belongs to whoever asked, so only that phone can give one.
            if turn.client.key() != phone.id {
                event["can_remember"] = false.into();
            }
            let danger = event["risk"] == "danger";
            event["may_answer"] = if danger {
                phone.permissions.danger
            } else {
                phone.permissions.approve
            }
            .into();
            event
        })
        .collect()
}
/// `POST /v1/approvals/ID`. Declining needs the same right as approving, so that a
/// phone which may only look cannot get in the way.
pub(super) fn answer(session: &Session, phone: &Phone, id: &str, call: &Call) -> Result {
    allowed(phone.permissions.approve, "Approve changes")?;
    let allow = match call.arg("decision") {
        "allow" => true,
        "deny" => false,
        _ => return Err(Fault::invalid("Choose allow or deny.")),
    };
    let client = client(phone);
    let (event, _) = session.gate.find(id, &client)?;
    if event["risk"] == "danger" && allow {
        if !phone.permissions.danger {
            return Err(not_allowed("Approve dangerous actions"));
        }
        confirm::check(
            phone,
            event["challenge"].as_str().unwrap_or_default(),
            "allow",
            &confirm::shown(&event),
            call.arg("signature"),
        )?;
    }
    session
        .gate
        .answer(id, allow, call.flag("remember"), client)?;
    Ok(api::ok())
}

/// `GET /v1/feed`: the whole current state, sent again whenever it is different.
///
/// `beat` is how many seconds of silence the phone accepts. An app that is open keeps
/// the short default. One that only stays connected asks for a long one, because every
/// line wakes the phone.
pub(super) fn feed(session: Arc<Session>, phone: &Phone, call: &Call) -> Response<Body> {
    struct State {
        silence: Duration,
        session: Arc<Session>,
        pin: super::Pin,
        turns: watch::Receiver<u64>,
        phones: watch::Receiver<u64>,
        sent: String,
        number: u64,
    }
    let state = State {
        silence: call
            .arg("beat")
            .parse()
            .map_or(HEARTBEAT, |s: u64| Duration::from_secs(s.clamp(15, 300))),
        pin: phone.pin,
        turns: session.turns.changes(),
        phones: session.phones.changes(),
        sent: String::new(),
        number: 0,
        session,
    };
    stream(futures_util::stream::unfold(
        state,
        |mut state| async move {
            let mut beat = false;
            loop {
                state.turns.borrow_and_update();
                state.phones.borrow_and_update();
                // Read again each time: the name or a permission may have changed.
                let super::Who::Phone(phone) = state.session.phones.who(&state.pin) else {
                    return None;
                };
                let body = snapshot(&state.session, &phone).await.to_string();
                if body != state.sent {
                    state.number += 1;
                    let text = format!("id: {}\ndata: {body}\n\n", state.number);
                    state.sent = body;
                    return Some((text, state));
                }
                if beat {
                    return Some((": here\n\n".into(), state));
                }
                let changed = async {
                    tokio::select! {
                        a = state.turns.changed() => a,
                        b = state.phones.changed() => b,
                    }
                };
                // An item that was held back becomes due without anything changing.
                let due = state.session.phones.next_due(&phone.id);
                let wait = due.map_or(state.silence, |due| due.min(state.silence));
                match tokio::time::timeout(wait, changed).await {
                    // Changes come in groups.
                    Ok(Ok(())) => tokio::time::sleep(Duration::from_millis(60)).await,
                    Ok(Err(_)) => return None,
                    Err(_) => beat = wait == state.silence,
                }
            }
        },
    ))
}
async fn snapshot(session: &Session, phone: &Phone) -> Value {
    let mut state = json!({"type":"state",
        "status":super::routes::own_status(session, phone).await.unwrap_or_default()});
    if phone.permissions.chat {
        let list = turns(session, phone);
        state["turns"] = list["turns"].clone();
        state["approvals"] = list["approvals"].clone();
        state["conversations"] = session.turns.conversations().into();
    }
    state["outbox"] = session
        .phones
        .waiting(&phone.id)
        .iter()
        .map(|i| i.id.as_str())
        .collect();
    state["calls"] = session.phones.calls_for(phone).into();
    state
}

/// The saved conversations. The archive's own route does the work, one path at a time.
pub(super) async fn conversations(
    session: &Arc<Session>,
    phone: &Phone,
    method: &Method,
    parts: &[&str],
    call: &Call,
) -> Result {
    let run = |path: &str, body: Value| {
        let (session, input) = (session.clone(), input(path, body));
        api::blocking(move || history::route(&session, &input))
    };
    match (method.as_str(), parts) {
        ("GET", []) => {
            // Picture sessions are listed for an app that can show them.
            let kind = if call.flag("pictures") { "" } else { "chat" };
            run("/conversations", json!({"kind":kind})).await
        }
        ("POST", ["handover"]) => handover::keep(session, phone, call).await,
        ("POST", [id, "show"]) => {
            allowed(phone.permissions.approve, "Approve changes")?;
            show(session, phone, id).await
        }
        ("GET", [id]) => {
            let mut chat = run("/conversation", json!({"id":id})).await?;
            for event in chat["events"].as_array_mut().into_iter().flatten() {
                *event = view(event, phone);
            }
            Ok(chat)
        }
        ("GET", [id, "markdown"]) => {
            let (session, id) = (session.clone(), (*id).to_owned());
            api::blocking(move || history::markdown(&session, &id)).await
        }
        ("POST", [id, "pin"]) => {
            let pinned = call.body["pinned"] == true;
            run("/conversations/pin", json!({"id":id,"pinned":pinned})).await
        }
        ("POST", [id, "delete"]) => run("/conversations/delete", json!({"id":id})).await,
        _ => Err(Fault::new("unknown", "unknown endpoint")),
    }
}
/// "Continue on the computer": the chat in Happy Bot's window there, which is started
/// when it does not run.
async fn show(session: &Arc<Session>, phone: &Phone, id: &str) -> Result {
    let (owner, wanted) = (session.clone(), id.to_owned());
    let private = api::blocking(move || Ok(owner.archive.get(&wanted)?.private_to.is_some()));
    if private.await? {
        return Err(Fault::invalid(
            "A temporary chat stays on the device that began it.",
        ));
    }
    desktop::bring(session, &format!("chat:{id}")).await?;
    direct::noted(phone, "open_conversation", &json!({"id":id}))?;
    Ok(api::ok())
}
pub(super) async fn meter(session: &Session, call: &Call) -> Result {
    let body = json!({"id":call.arg("conversation_id"),"model":call.arg("model")});
    context::preview(session, &input("/context/usage", body)).await
}
