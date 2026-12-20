//! Picture sessions: what one visit to the start screen's "Make a picture"
//! made, kept so Conversations can open it again (reference
//! `picture_sessions.py`).
//!
//! A session is `<data>/pictures/sessions/<id>.json` (0600):
//! `{"id","kind":"pictures","title","created","updated","pinned","pictures":
//! [{"id","asked","prompt","size","edited","cost","created"}]}`. Its title is
//! the first request. Ids use the conversations' alphabet
//! (`history::valid_id`), so an id never names another path. Sessions are
//! listed beside chats (`summaries`), pinned and deleted from Conversations,
//! and expire with them unless pinned (`prune`). Deleting a session deletes
//! its pictures. `shown_ids` is every picture a session or a saved chat's
//! picture card still shows, so `kept::prune` never removes one in view.
//! One process-wide lock serializes changes; every call blocks on the disk.
use super::super::{
    api::{Fault, Result},
    history::valid_id,
    platform, store,
};
use super::kept;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    sync::Mutex,
};

const TITLE_CHARS: usize = 80;
static LOCK: Mutex<()> = Mutex::new(());
static UNSAVED: Mutex<BTreeMap<String, Value>> = Mutex::new(BTreeMap::new());

pub(super) fn temporary(id: &str) -> bool {
    UNSAVED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(id)
}

/// Clean up interrupted previews at startup and on orderly daemon exit.
pub(in crate::linux) struct PreviewCleanup;
impl PreviewCleanup {
    pub fn start() -> Self {
        kept::clear_previews();
        Self
    }
}
impl Drop for PreviewCleanup {
    fn drop(&mut self) {
        kept::clear_previews();
    }
}

fn folder() -> PathBuf {
    kept::folder().join("sessions")
}
fn path(id: &str) -> Option<PathBuf> {
    valid_id(id).then(|| folder().join(format!("{id}.json")))
}
fn load(id: &str) -> Option<Value> {
    if let Some(record) = UNSAVED.lock().ok()?.get(id) {
        return Some(record.clone());
    }
    let record = store::json(&path(id)?, Value::Null).ok()?;
    (record["id"] == id && record["pictures"].is_array()).then_some(record)
}
fn save(record: &Value) -> Result<()> {
    let id = record["id"].as_str().ok_or_else(store::storage)?;
    if temporary(id)
        || record["pictures"].as_array().is_some_and(|list| {
            list.iter()
                .any(|v| v["id"].as_str().is_some_and(kept::temporary))
        })
    {
        UNSAVED
            .lock()
            .map_err(|_| store::storage())?
            .insert(id.into(), record.clone());
        return Ok(());
    }
    let target = path(id).ok_or_else(store::storage)?;
    store::save(&target, record)
}
fn new_id() -> Result<String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|_| Fault::failed("Could not allocate an identifier."))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
/// Add pictures to a session, starting one when `id` is empty or gone.
pub(super) fn add(id: &str, asked: &str, made: &[Value]) -> Result {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    let now = store::now();
    let start_temporary = !temporary(id)
        && made
            .iter()
            .any(|v| v["id"].as_str().is_some_and(kept::temporary));
    let mut record = if id.is_empty() || start_temporary { None } else { load(id) }.map_or_else(
        || -> Result {
            Ok(json!({"id":new_id()?,"kind":"pictures",
                "title":asked.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(TITLE_CHARS).collect::<String>(),
                "created":now,"updated":now,"pinned":false,"pictures":[]}))
        },
        Ok,
    )?;
    let list = record["pictures"]
        .as_array_mut()
        .ok_or_else(store::storage)?;
    for item in made {
        list.push(
            json!({"id":item["id"],"asked":asked,"prompt":item["prompt"],"size":item["size"],
            "edited":item["edited"].as_bool().unwrap_or(false),"cost":item["cost"],
            "created":item["created"].as_u64().unwrap_or(now as u64)}),
        );
    }
    record["updated"] = now.into();
    save(&record)?;
    Ok(record)
}
/// A session with each picture's kept `file` ("" when it is gone).
pub(super) fn shown(id: &str) -> Option<Value> {
    let mut record = load(id)?;
    for item in record["pictures"].as_array_mut()? {
        let file = kept::picture(item["id"].as_str().unwrap_or_default())
            .map(|r| r["file"].clone())
            .unwrap_or_else(|_| "".into());
        item["file"] = file;
    }
    Some(record)
}
/// Delete one picture and take it out of its session.
pub(super) fn remove_picture(session: &str, picture: &str) -> Result<()> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    kept::delete(picture);
    if let Some(mut record) = (!session.is_empty()).then(|| load(session)).flatten() {
        if let Some(list) = record["pictures"].as_array_mut() {
            list.retain(|item| item["id"] != picture);
        }
        record["updated"] = store::now().into();
        save(&record)?;
    }
    Ok(())
}
fn ids() -> Vec<String> {
    fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_suffix(".json")
                .filter(|id| valid_id(id))
                .map(str::to_owned)
        })
        .collect()
}
/// Each session as a Conversations list entry, `kind` "pictures".
pub(in crate::linux) fn summaries() -> Vec<Value> {
    ids()
        .iter()
        .filter_map(|id| load(id))
        .map(|r| {
            let title = r["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Pictures");
            json!({"id":r["id"],"kind":"pictures","title":title,
                "created":r["created"].as_f64().unwrap_or(0.),"updated":r["updated"].as_f64().unwrap_or(0.),
                "pinned":r["pinned"]==true,"requests":r["pictures"].as_array().map_or(0,Vec::len)})
        })
        .collect()
}
/// Delete a session and its pictures; false when there is no such session.
pub(in crate::linux) fn delete(id: &str) -> bool {
    let Ok(_guard) = LOCK.lock() else {
        return false;
    };
    let Some(record) = load(id) else {
        return false;
    };
    for item in record["pictures"].as_array().into_iter().flatten() {
        kept::delete(item["id"].as_str().unwrap_or_default());
    }
    if UNSAVED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(id)
        .is_some()
    {
        return true;
    }
    path(id).is_some_and(|p| fs::remove_file(p).is_ok())
}
/// Pin or unpin a session; false when there is no such session.
pub(in crate::linux) fn set_pinned(id: &str, pinned: bool) -> bool {
    let Ok(_guard) = LOCK.lock() else {
        return false;
    };
    let Some(mut record) = load(id) else {
        return false;
    };
    record["pinned"] = pinned.into();
    save(&record).is_ok()
}
/// Delete every session; returns how many.
pub(in crate::linux) fn delete_all() -> usize {
    UNSAVED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    kept::clear_previews();
    ids().iter().filter(|id| delete(id)).count()
}
/// Delete sessions unused for `days` (all when 0), except pinned ones.
pub(in crate::linux) fn prune(days: u64) -> usize {
    let cutoff = store::now() - days as f64 * 86400.;
    summaries()
        .iter()
        .filter(|s| {
            days == 0 || (s["updated"].as_f64().unwrap_or(0.) < cutoff && s["pinned"] != true)
        })
        .filter(|s| delete(s["id"].as_str().unwrap_or_default()))
        .count()
}
/// Picture ids a session or a saved chat's picture card still shows.
pub(super) fn shown_ids() -> BTreeSet<String> {
    let mut kept = BTreeSet::new();
    for id in ids() {
        for item in load(&id)
            .and_then(|r| r["pictures"].as_array().cloned())
            .unwrap_or_default()
        {
            kept.extend(item["id"].as_str().map(str::to_owned));
        }
    }
    let chats = platform::data_root().join("conversations");
    for entry in fs::read_dir(chats).into_iter().flatten().flatten() {
        if entry.path().extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Ok(chat) = store::json(&entry.path(), Value::Null) else {
            continue;
        };
        for event in chat["events"].as_array().into_iter().flatten() {
            if event["card"]["kind"] == "pictures" {
                for item in event["card"]["pictures"].as_array().into_iter().flatten() {
                    kept.extend(item["id"].as_str().map(str::to_owned));
                }
            }
        }
    }
    kept
}
