//! What a phone does on this computer without a model: a note, a task, rewriting text,
//! its voice, and one tool pressed like a button.
//!
//! A note or a task carries the phone's `request_id`. It is written to the ledger first,
//! so a request that the phone repeats after a lost reply changes nothing the second
//! time. A failed one is taken out again and may be repeated. Each change is in the
//! action history under the phone's name. The owners do the work: `tasks`,
//! `rewrite` and `speech`.
use super::{
    super::{
        Session, api,
        api::{Fault, Result},
        controls, history, home, permissions, pim, rewrite, routines, speech, system_tools, tasks,
        tools,
    },
    chat, ledger,
    routes::Call,
    store::Phone,
};
use axum::body::Body;
use serde_json::{Value, json};
use std::{future::Future, sync::Arc, time::Duration};

/// Runs `job` unless this phone's `request_id` has been carried out already.
pub(super) async fn once(
    session: &Session,
    phone: &Phone,
    call: &Call,
    job: impl Future<Output = Result>,
) -> Result {
    let request = call.arg("request_id");
    if !history::valid_id(request) {
        return Err(Fault::invalid("Give the request an id of 4 to 64 letters."));
    }
    let _order = session.phones.asking.lock().await;
    if ledger::find(&phone.id, request)?.is_some() {
        return Ok(json!({"ok":true,"repeated":true}));
    }
    ledger::add(&phone.id, request, "")?;
    let result = job.await;
    if result.is_err() {
        ledger::take_back(&phone.id, request)?;
    }
    result
}
/// Writes a direct change to the action history under the phone's name.
pub(super) fn noted(phone: &Phone, tool: &str, arguments: &Value) -> Result<()> {
    permissions::audit_for(
        &json!({"name":tool,"arguments":arguments}),
        "change",
        "ran without asking",
        &chat::client(phone),
        None,
    )
}
/// Runs one tool for a phone as a button would, without a model. The tool settings of
/// the computer count, and the history has the result. The caller has checked the
/// permission, and for `danger` the signature.
pub(super) async fn by_tool(
    session: &Session,
    phone: &Phone,
    name: &str,
    args: &Value,
    risk: &str,
) -> Result<String> {
    let settings = session.settings();
    let config = &settings.value;
    if !tools::enabled(config, name) {
        return Err(Fault::denied(
            "The tools for this are switched off in Happy Bot's settings.",
        ));
    }
    let result = match name {
        "seek_media" => system_tools::media::run(name, args).await,
        "home_control" => home::run(config, name, args).await,
        "add_event" | "change_event" | "delete_event" => pim::run(config, name, args).await,
        "save_routine" | "delete_routine" => routines::run(session, name, args),
        _ => controls::run(session, name, args).await,
    };
    permissions::audit_for(
        &json!({"name":name,"arguments":args}),
        risk,
        if result.is_ok() {
            "ran from the phone"
        } else {
            "failed from the phone"
        },
        &chat::client(phone),
        None,
    )?;
    result
}
/// `GET /v1/clipboard`. The history says that a phone took it, and not what it was.
pub(super) async fn clipboard(session: &Session, phone: &Phone) -> Result<String> {
    const LONGEST: usize = 200_000;
    clipboard_on(session, "clipboard_text")?;
    let text = system_tools::clipboard::current().await?;
    if text.len() > LONGEST {
        return Err(Fault::invalid(
            "What is on the computer's clipboard is too long to send.",
        ));
    }
    noted(phone, "clipboard_text", &json!({}))?;
    Ok(text)
}
/// `POST /v1/clipboard`. The text stays out of the history, as it may be a password.
pub(super) async fn fill_clipboard(session: &Session, phone: &Phone, text: &str) -> Result<()> {
    clipboard_on(session, "set_clipboard")?;
    if text.is_empty() {
        return Err(Fault::invalid("There is no text to put on the clipboard."));
    }
    system_tools::clipboard::run("set_clipboard", &json!({"text":text})).await?;
    let length = text.chars().count();
    noted(phone, "set_clipboard", &json!({"characters":length}))
}
fn clipboard_on(session: &Session, tool: &str) -> Result<()> {
    if tools::enabled(&session.settings().value, tool) {
        return Ok(());
    }
    Err(Fault::denied(
        "Using the clipboard is switched off in Happy Bot's settings.",
    ))
}
/// `POST /v1/notes` and `POST /v1/tasks`: one line in the person's own list.
pub(super) async fn add(
    session: &Arc<Session>,
    phone: &Phone,
    call: &Call,
    tool: &'static str,
) -> Result {
    let mut fields = json!({"text":call.arg("text")});
    if tool == "add_todo" {
        for key in ["due", "reminder", "group", "priority", "repeat"] {
            if let Some(value) = call.body.get(key).filter(|v| v.is_string()) {
                fields[key] = value.clone();
            }
        }
    }
    let (owner, arguments) = (session.clone(), fields.clone());
    once(session, phone, call, async {
        let message = api::blocking(move || tasks::run(&owner, tool, &arguments)).await?;
        noted(phone, tool, &fields)?;
        Ok(json!({"ok":true,"message":message}))
    })
    .await
}
/// `POST /v1/rewrite`: the desktop's rewriting, for text the phone sends.
pub(super) async fn rewritten(session: &Session, call: &Call) -> Result {
    let request = super::input("/selection/rewrite", call.body.clone());
    rewrite::route(session, &request).await
}
/// `POST /v1/voice/text`: what was said in a recording of raw 16 kHz mono samples.
pub(super) async fn heard(session: &Session, body: Body) -> Result {
    let sound = axum::body::to_bytes(body, speech::remote::MAX_SOUND);
    let sound = tokio::time::timeout(Duration::from_secs(60), sound)
        .await
        .map_err(|_| Fault::new("timeout", "The recording did not arrive in time."))?
        .map_err(|_| Fault::invalid("The recording is longer than two minutes."))?;
    let text = speech::remote::hear(session, sound.into()).await?;
    Ok(json!({"ok":true,"text":text}))
}
