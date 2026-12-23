//! Calendar, contacts, mail, world clocks and remembered facts for a phone.
//!
//! `pim`, `clocks` and `preferences` own them and hold the accounts. No password, server
//! address or setting goes to a phone. Mail is only listed here. Reading, summing up,
//! drafting and sending happen in a chat, where the exact message is approved first.
use super::{
    super::{
        Session, api,
        api::{Fault, Result},
        clocks, pim, preferences,
    },
    direct, input,
    routes::Call,
    store::Phone,
};
use axum::http::Method;
use serde_json::{Value, json};
use std::sync::Arc;

/// `GET /v1/calendar?start=YYYY-MM-DD&days=`, and the world clocks with it.
pub(super) async fn agenda(session: &Arc<Session>, call: &Call) -> Result {
    let mut request = input("/calendar/events", json!({}));
    request.method = Method::GET;
    for key in ["start", "days"] {
        if !call.arg(key).is_empty() {
            request.query.insert(key.into(), call.arg(key).to_owned());
        }
    }
    let mut reply = pim::route(session.clone(), &request).await?;
    let owner = session.clone();
    let mut request = input("/calendar/clocks", json!({}));
    request.method = Method::GET;
    let known = api::blocking(move || clocks::route(&owner, &request)).await?;
    reply["clocks"] = known["clocks"].clone();
    Ok(reply)
}
/// `POST /v1/calendar` `{request_id, action, …}`: `add`, `change` or `delete`. The fields
/// are those of the calendar tools. The phone has asked its person first.
pub(super) async fn change_event(session: &Arc<Session>, phone: &Phone, call: &Call) -> Result {
    let tool = match call.arg("action") {
        "add" => "add_event",
        "change" => "change_event",
        "delete" => "delete_event",
        _ => return Err(Fault::invalid("Choose what to do with the event.")),
    };
    let mut args = json!({});
    for key in [
        "id", "title", "start", "end", "last_day", "location", "notes",
    ] {
        if let Some(value) = call.body.get(key).filter(|v| v.is_string()) {
            args[key] = value.clone();
        }
    }
    direct::once(session, phone, call, async {
        direct::by_tool(session, phone, tool, &args, "change").await?;
        Ok(api::ok())
    })
    .await
}
/// `GET /v1/contacts?q=`.
pub(super) async fn contacts(session: &Session, call: &Call) -> Result {
    let settings = session.settings();
    if !pim::offered(&settings.value, "find_contact") {
        return Ok(json!({"ok":true,"set_up":false,"contacts":[]}));
    }
    let args = json!({"words":call.arg("q")});
    let found = pim::run(&settings.value, "find_contact", &args).await?;
    let list: Value = serde_json::from_str(&found).unwrap_or_default();
    Ok(json!({"ok":true,"set_up":true,"contacts":list}))
}
/// `GET /v1/mail`: who wrote, about what and when, for unread messages.
pub(super) async fn unread(session: &Session) -> Result {
    let settings = session.settings();
    if !pim::offered(&settings.value, "list_mail") {
        return Ok(json!({"ok":true,"set_up":false,"messages":[]}));
    }
    let messages = pim::unread(&settings.value).await?;
    Ok(json!({"ok":true,"set_up":true,"messages":messages,
        "can_send":pim::offered(&settings.value, "send_mail")}))
}

/// `GET /v1/facts`: what Happy Bot was asked to remember.
pub(super) fn facts(session: &Session) -> Value {
    json!({"ok":true,"facts":session.settings().value.agent.remembered_facts})
}
/// `POST /v1/facts` `{request_id, action, fact?, old?, local_only?}`: `add`, `edit` or
/// `delete`. `old` is the fact exactly as it was read, so a stale list changes nothing.
pub(super) async fn change_fact(session: &Arc<Session>, phone: &Phone, call: &Call) -> Result {
    let action = call.arg("action");
    if !matches!(action, "add" | "edit" | "delete") {
        return Err(Fault::invalid("Choose what to do with the fact."));
    }
    let mut body = json!({"action":action,"fact":call.arg("fact").trim(),"old":call.body["old"]});
    if call.body["local_only"].is_boolean() {
        body["local_only"] = call.body["local_only"].clone();
    }
    direct::once(session, phone, call, async {
        let change = preferences::Update::Settings(input("/memory", body));
        session.clone().save_and_apply(change).await?;
        // The history says that a fact changed, and not which one.
        direct::noted(phone, "change_remembered_facts", &json!({"action":action}))?;
        Ok(facts(session))
    })
    .await
}
