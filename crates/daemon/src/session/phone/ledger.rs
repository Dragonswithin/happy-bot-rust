//! Which requests a phone has already sent, so that none runs twice.
//!
//! A phone gives every request its own id and sends it again when the reply was lost.
//! The id is written to `phones/requests.json` before the turn starts, so it holds
//! across a restart: a request that was interrupted by one is reported, never repeated.
//! A direct change (`direct`) is listed the same way, without a turn, and a chat that
//! the phone hands over (`handover`) with the conversation it became.
//! Entries hold ids and times only, no text. They live for a week. Blocking, but small;
//! `Hub::asking` keeps callers in order.
use super::{super::api::Result, files, store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Mutex;

const KEEP: f64 = 7. * 86400.;
const MAX: usize = 1000;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Entry {
    phone: String,
    request: String,
    pub turn: String,
    #[serde(default)]
    pub conversation: String,
    at: f64,
}

static LOCK: Mutex<()> = Mutex::new(());

fn path() -> std::path::PathBuf {
    store::folder().join("requests.json")
}
fn read() -> Result<Vec<Entry>> {
    let value = files::json(&path(), Value::Null)?;
    // A damaged list must not look like an empty one: that could repeat a request.
    if value.is_null() {
        return Ok(vec![]);
    }
    serde_json::from_value(value["requests"].clone()).map_err(|_| files::storage())
}
fn edit(change: impl FnOnce(&mut Vec<Entry>)) -> Result<()> {
    let _guard = LOCK.lock().map_err(|_| files::storage())?;
    let mut list = read()?;
    change(&mut list);
    let now = files::now();
    list.retain(|e| now - e.at < KEEP);
    let extra = list.len().saturating_sub(MAX);
    list.drain(..extra);
    files::save(&path(), &json!({"requests":list}))
}
pub(super) fn find(phone: &str, request: &str) -> Result<Option<Entry>> {
    let _guard = LOCK.lock().map_err(|_| files::storage())?;
    Ok(read()?
        .into_iter()
        .find(|e| e.phone == phone && e.request == request))
}
pub(super) fn add(phone: &str, request: &str, turn: &str) -> Result<()> {
    edit(|list| {
        list.push(Entry {
            phone: phone.into(),
            request: request.into(),
            turn: turn.into(),
            conversation: String::new(),
            at: files::now(),
        })
    })
}
/// Lists a request that became a saved chat without a turn of this computer.
pub(super) fn add_chat(phone: &str, request: &str, conversation: &str) -> Result<()> {
    edit(|list| {
        list.push(Entry {
            phone: phone.into(),
            request: request.into(),
            turn: String::new(),
            conversation: conversation.into(),
            at: files::now(),
        })
    })
}
/// Forgets a request that failed before it changed anything, so it may come again.
pub(super) fn take_back(phone: &str, request: &str) -> Result<()> {
    edit(|list| list.retain(|e| e.phone != phone || e.request != request))
}
/// Remembers where a request's answer is saved.
pub(super) fn note(turn: &str, conversation: &str) -> Result<()> {
    edit(|list| {
        if let Some(entry) = list.iter_mut().find(|e| e.turn == turn) {
            entry.conversation = conversation.into();
        }
    })
}
pub(super) fn forget(phone: &str) -> Result<()> {
    edit(|list| list.retain(|e| e.phone != phone))
}
