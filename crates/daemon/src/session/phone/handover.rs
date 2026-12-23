//! `POST /v1/conversations/handover`: a chat that a phone held by itself arrives here.
//!
//! While no path reached this computer, the phone asked a model provider that its person
//! entered there. Nothing of that touched the computer. Afterwards the phone sends the
//! whole chat once, and `history::handover` saves it as an ordinary conversation that
//! begins with a notice saying where it was held.
//!
//! This file reads and checks the request (the link contract's limits: 400 entries, and
//! `routes` already refuses a body over 1 MiB), words the notice and keeps the phone's
//! `request_id` in `ledger` for a week, so that a repeated request gets the first answer.
//! The chat is saved before the ledger knows it. Its id comes from the phone and the
//! request, so a request that was interrupted in between finds the same chat again.
//! Nothing is kept while saving chats is switched off: the phone then keeps the chat.
use super::{
    super::{
        Session, api,
        api::{Fault, Result},
        history,
        history::handover::{Entry, Held},
    },
    ledger,
    routes::Call,
    store::Phone,
};
use chrono::TimeZone;
use serde_json::{Value, json};
use std::sync::Arc;

/// The most questions and answers of one chat (link contract, "Chat").
const MAX_ENTRIES: usize = 400;
/// The longest model name that the notice repeats.
const MAX_MODEL: usize = 80;

/// One line without control characters, cut after `most` characters.
fn one_line(raw: &str, most: usize) -> String {
    let flat: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(most).collect()
}
/// The questions and answers of the request. Empty ones are left out.
fn entries(sent: &Value) -> Result<Vec<Entry>> {
    let list = sent
        .as_array()
        .ok_or_else(|| Fault::invalid("Send the chat's questions and answers as entries."))?;
    if list.len() > MAX_ENTRIES {
        return Err(Fault::invalid(
            "A chat that is handed over has at most 400 questions and answers.",
        ));
    }
    let mut found = vec![];
    for entry in list {
        let user = match entry["who"].as_str() {
            Some("user") => true,
            Some("assistant") => false,
            _ => return Err(Fault::invalid("Each entry is from user or assistant.")),
        };
        let (Some(text), Some(at)) = (entry["text"].as_str(), entry["at"].as_f64()) else {
            return Err(Fault::invalid(
                "Each entry needs its text and its time in Unix seconds.",
            ));
        };
        if !text.trim().is_empty() {
            found.push(Entry {
                user,
                text: text.to_owned(),
                at,
            });
        }
    }
    if found.is_empty() {
        return Err(Fault::invalid("There is nothing in this chat to keep."));
    }
    Ok(found)
}
/// What the saved chat says first: where it was held, when, and what answered.
fn notice(phone: &str, started: f64, model: &str) -> String {
    let day = chrono::Local
        .timestamp_opt(started as i64, 0)
        .single()
        .filter(|_| started > 0.)
        .map(|t| t.format(" on %-d %B %Y").to_string())
        .unwrap_or_default();
    let answered = if model.is_empty() {
        "The answers came from a model that the phone asked directly.".to_owned()
    } else {
        format!("The answers came from {model}, which the phone asked directly.")
    };
    format!(
        "{phone} held this chat by itself{day}, while it could not reach this computer. {answered}"
    )
}

pub(super) async fn keep(session: &Arc<Session>, phone: &Phone, call: &Call) -> Result {
    let request = call.arg("request_id");
    if !history::valid_id(request) {
        return Err(Fault::invalid("Give the request an id of 4 to 64 letters."));
    }
    let started = call.body["started"]
        .as_f64()
        .ok_or_else(|| Fault::invalid("Say when the chat began, in Unix seconds."))?;
    let entries = entries(&call.body["entries"])?;
    let model = one_line(call.arg("model"), MAX_MODEL);
    let done = |conversation: &str| json!({"ok":true,"conversation_id":conversation});
    // One at a time, so that the same request on two connections is found here.
    let _order = session.phones.asking.lock().await;
    if let Some(known) = ledger::find(&phone.id, request)? {
        if !known.turn.is_empty() || known.conversation.is_empty() {
            return Err(Fault::new(
                "conflict",
                "That request id was used for something else.",
            ));
        }
        return Ok(done(&known.conversation));
    }
    if session.settings().value.history_days <= 0 {
        return Err(Fault::new(
            "disabled",
            "Saving chats is switched off on the computer, so this chat stays on the phone.",
        ));
    }
    let held = Held {
        key: format!("{}\n{request}", phone.id),
        title: call.arg("title").to_owned(),
        started,
        notice: notice(&phone.name, started, &model),
        model,
        entries,
    };
    let owner = session.clone();
    let conversation = api::blocking(move || owner.archive.keep_held(held)).await?;
    ledger::add_chat(&phone.id, request, &conversation)?;
    session.turns.conversations_changed();
    Ok(done(&conversation))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_checked_one_by_one() {
        let good = json!([
            {"who":"user","text":"Hi","at":10},
            {"who":"assistant","text":" \n","at":11},
            {"who":"assistant","text":"Hello","at":11.5},
        ]);
        let read = entries(&good).unwrap();
        assert_eq!(read.len(), 2, "an empty answer is left out");
        assert!(read[0].user && !read[1].user);
        assert_eq!((read[1].text.as_str(), read[1].at), ("Hello", 11.5));
        let many = vec![json!({"who":"user","text":"x","at":1}); MAX_ENTRIES + 1];
        for bad in [
            json!({}),
            json!([]),
            json!([{"who":"user","text":" ","at":1}]),
            json!([{"who":"system","text":"x","at":1}]),
            json!([{"who":"user","text":7,"at":1}]),
            json!([{"who":"user","text":"x","at":"now"}]),
            json!([{"who":"user","text":"x"}]),
            json!(many),
        ] {
            assert!(entries(&bad).is_err(), "{bad}");
        }
        assert_eq!(entries(&json!(many[1..])).unwrap().len(), MAX_ENTRIES);
    }

    #[test]
    fn the_notice_names_the_phone_and_the_model() {
        let with = notice("Ana's phone", 0., "small-model");
        assert_eq!(
            with,
            "Ana's phone held this chat by itself, while it could not reach this computer. The answers came from small-model, which the phone asked directly."
        );
        let dated = notice("Phone", 1_766_400_000., "");
        assert!(
            dated.contains(" on 2") && dated.contains(" 2025, while"),
            "{dated}"
        );
        assert!(dated.ends_with("a model that the phone asked directly."));
        assert_eq!(one_line(" gpt\n4 \t mini ", 80), "gpt 4 mini");
        assert_eq!(one_line(&"é".repeat(200), 80).chars().count(), 80);
    }
}
