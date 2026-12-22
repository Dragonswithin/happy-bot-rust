//! The everyday lists and switches that a phone reaches without a model: tasks, notes,
//! reminders and timers, typed commands, and the computer's quick controls.
//!
//! Reading needs `look`; `routes` has checked `approve` before a change gets here. Each
//! change of a list carries a `request_id` and happens once (`direct::once`). A quick
//! control names the state it wants, so repeating it is harmless and needs no id. Times
//! travel as Unix seconds, because the phone may be in another time zone. The owners do
//! the work and keep their rules: `tasks`, `reminders` and `controls`, which also refuses
//! what is `danger` and what is switched off in the tool settings.
use super::{
    super::{
        Session, api,
        api::{Fault, Result},
        controls, reminders, tasks,
    },
    chat, direct,
    routes::Call,
    store::Phone,
};
use axum::http::Method;
use chrono::{DateTime, Local};
use serde_json::{Value, json};
use std::sync::Arc;

const NOTES: usize = 200;

/// `GET /v1/tasks`, and `POST /v1/tasks/ID` for one that exists.
pub(super) async fn tasks(session: &Arc<Session>) -> Result {
    let session = session.clone();
    let mut request = super::input("/tasks", json!({}));
    request.method = Method::GET;
    api::blocking(move || tasks::route(&session, &request)).await
}
pub(super) async fn change_task(
    session: &Arc<Session>,
    phone: &Phone,
    id: &str,
    call: &Call,
) -> Result {
    let action = call.arg("action");
    if !matches!(action, "edit" | "complete" | "reopen" | "delete") {
        return Err(Fault::invalid("Choose what to do with the task."));
    }
    let mut fields = json!({"id":id,"action":action});
    if action == "edit" {
        for key in ["text", "due", "reminder", "group", "priority", "repeat"] {
            if let Some(value) = call.body.get(key).filter(|v| v.is_string()) {
                fields[key] = value.clone();
            }
        }
    }
    let (owner, body) = (session.clone(), fields.clone());
    direct::once(session, phone, call, async {
        let reply =
            api::blocking(move || tasks::route(&owner, &super::input("/tasks", body))).await?;
        direct::noted(phone, &format!("{action}_todo"), &fields)?;
        Ok(reply)
    })
    .await
}

/// `GET /v1/notes?contains=`: the newest first.
pub(super) async fn notes(session: &Arc<Session>, call: &Call) -> Result {
    let (session, needle) = (session.clone(), call.arg("contains").to_owned());
    let notes = api::blocking(move || tasks::notes(&session, &needle, NOTES)).await?;
    Ok(json!({"ok":true,"notes":notes}))
}

/// `GET /v1/reminders`: reminders, alarms and timers that are still to come.
pub(super) fn reminders() -> Result {
    reminders::route(&super::input("/reminders", json!({})))
}
/// `POST /v1/reminders`: `at` in Unix seconds, or `in_minutes`.
pub(super) async fn remind(session: &Session, phone: &Phone, call: &Call) -> Result {
    let mut fields = json!({"text":call.arg("text"),
        "kind":if call.arg("kind") == "alarm" { "alarm" } else { "reminder" }});
    if let Some(at) = call.body["at"].as_i64() {
        let time = DateTime::from_timestamp(at, 0)
            .ok_or_else(|| Fault::invalid("Choose a date and a time."))?;
        fields["at"] = json!(
            time.with_timezone(&Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        );
    } else {
        fields["in_minutes"] = call.body["in_minutes"].clone();
    }
    let client = chat::client(phone);
    direct::once(session, phone, call, async {
        let message = controls::for_phone(session, &client, "set_reminder", fields).await?;
        Ok(json!({"ok":true,"message":message}))
    })
    .await
}
pub(super) async fn forget_reminder(
    session: &Session,
    phone: &Phone,
    id: &str,
    call: &Call,
) -> Result {
    let fields = json!({"id":id});
    direct::once(session, phone, call, async {
        let reply = reminders::route(&super::input("/reminders/cancel", fields.clone()))?;
        direct::noted(phone, "cancel_reminder", &fields)?;
        Ok(reply)
    })
    .await
}

/// `POST /v1/commands`: a typed command such as "timer 10m".
pub(super) async fn command(session: &Session, phone: &Phone, call: &Call) -> Result {
    let (client, text) = (chat::client(phone), call.arg("text"));
    direct::once(session, phone, call, async {
        controls::command_for_phone(session, &client, text).await
    })
    .await
}

/// `POST /v1/quick`: one control, answered with the state read back.
pub(super) async fn quick(session: &Session, phone: &Phone, call: &Call) -> Result {
    let request = super::input("/quick-settings", call.body.clone());
    controls::set_for_phone(session, &chat::client(phone), &request).await
}
/// What a typed command would do, for the search reply.
pub(super) fn suggestion(session: &Session, text: &str) -> Value {
    controls::command_title(session, text).map_or(Value::Null, |title| json!({"title":title}))
}
