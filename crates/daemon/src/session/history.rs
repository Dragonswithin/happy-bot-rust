//! Private, version-one conversation archives and the session's turn registry.
//! Claim, forget and finish are serialized. A cancelled turn that outlives
//! "clear history" cannot put its old contents back on disk.
//!
//! The Conversations routes also list, pin, delete, clear and expire the
//! start screen's picture sessions (`pictures::sessions`, `kind` "pictures"),
//! as the reference `conversation_routes.py` does. `handover` saves a chat
//! that a paired phone held by itself.
use super::{
    Session, accounting,
    api::{self, Fault, Input, Result},
    pictures::sessions,
    platform, store,
};
mod backup;
#[cfg(target_os = "linux")]
pub(super) mod handover;
pub(super) use backup::{export, import};
use happy_bot_platform::disk::{self, Stamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::sync::Notify;

/// How long a search through what was said may read saved chats.
const SAID_LIMIT: Duration = Duration::from_secs(4);

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Chat {
    version: u8,
    pub id: String,
    pub title: String,
    pub created: f64,
    pub updated: f64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub workspace: String,
    pub messages: Vec<Value>,
    events: Vec<Value>,
    #[serde(default)]
    pub context_usage: Value,
    // A conversation that included a turn with retention off stays in
    // memory even if the user later enables history for new conversations.
    #[serde(skip)]
    pub temporary: bool,
    // The one client that sees this temporary chat in lists (`Client::key`).
    #[serde(skip)]
    pub private_to: Option<String>,
    #[serde(flatten)]
    other: BTreeMap<String, Value>,
}
fn missing() -> Fault {
    Fault::missing("That conversation is no longer saved.")
}
pub(super) fn valid_id(s: &str) -> bool {
    (4..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn directory() -> Result<PathBuf> {
    let folder = platform::data_root().join("conversations");
    if folder.is_symlink() && !platform::locations::valid_link("history", &folder) {
        return Err(store::storage());
    }
    Ok(folder)
}
fn path(id: &str) -> Result<PathBuf> {
    if !valid_id(id) {
        return Err(missing());
    }
    Ok(directory()?.join(format!("{id}.json")))
}
fn title(text: &str) -> String {
    let title = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.chars().count() <= 80 {
        return title;
    }
    let cropped = title.chars().take(79).collect::<String>();
    format!("{}…", cropped.trim_end())
}
impl Chat {
    /// The model ID (or name) of the last answer a person asked for here,
    /// which the next request names (`context::prepare`).
    pub(super) fn previous_model(&self) -> String {
        self.events
            .iter()
            .rev()
            .find(|e| {
                e["type"] == "done" && e["stop"] == "answered" && e["origin"] != "application"
            })
            .and_then(|e| {
                e["model_id"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .or_else(|| e["model"].as_str())
            })
            .unwrap_or_default()
            .to_owned()
    }
    pub(super) fn new(text: &str) -> Result<Self> {
        let now = store::now();
        Ok(Self {
            version: 1,
            id: store::random_id()?,
            title: title(text),
            created: now,
            updated: now,
            pinned: false,
            model: String::new(),
            workspace: String::new(),
            messages: vec![],
            events: vec![],
            context_usage: Value::Null,
            temporary: false,
            private_to: None,
            other: Default::default(),
        })
    }
    fn from_disk(id: &str) -> Result<Self> {
        let data = store::bytes(&path(id)?, 32 * 1024 * 1024)
            .map_err(|_| store::storage())?
            .ok_or_else(missing)?;
        let mut chat: Self = serde_json::from_slice(&data).map_err(|_| store::storage())?;
        chat.validate(id)?;
        chat.recover_previews();
        Ok(chat)
    }
    // Older builds kept a 20,000-character preview in events. Recover
    // only an exact prefix of the same turn's corresponding visible answer.
    fn recover_previews(&mut self) {
        let turns = self.messages.split(|m| m["role"] == "user");
        for (events, messages) in self.events.split_mut(|e| e["type"] == "user").zip(turns) {
            let answers = messages
                .iter()
                .filter(|m| m["role"] == "assistant")
                .filter_map(|m| m["text"].as_str())
                .filter(|t| !t.is_empty());
            let shown = events.iter_mut().filter(|e| e["type"] == "text_delta");
            for (event, answer) in shown.zip(answers) {
                if let Some(text) = event["text"].as_str()
                    && text.len() >= 20_000
                    && answer.len() > text.len()
                    && text.chars().count() == 20_000
                    && answer.starts_with(text)
                {
                    event["text"] = answer.into();
                }
            }
        }
    }
    fn validate(&self, id: &str) -> Result<()> {
        let chat = self;
        if !valid_id(id)
            || chat.id != id
            || chat.version != 1
            || !chat.events.iter().all(Value::is_object)
            || !chat.messages.iter().all(|m| {
                matches!(
                    m["role"].as_str(),
                    Some("system" | "assistant" | "user" | "tool")
                )
            })
        {
            return Err(store::storage());
        }
        Ok(())
    }
    fn save(&self) -> Result<()> {
        store::save(
            &path(&self.id)?,
            &serde_json::to_value(self).map_err(|_| store::storage())?,
        )
    }
    /// Names the files that came with the question that was just recorded.
    pub fn with_files(&mut self, names: Vec<Value>) {
        if let Some(question) = self.events.last_mut().filter(|e| e["type"] == "user")
            && !names.is_empty()
        {
            question["files"] = names.into();
        }
    }
    pub fn record(&mut self, mut event: Value) {
        match event["type"].as_str().unwrap_or_default() {
            "context_usage" => {
                self.context_usage = event;
                return;
            }
            "start" | "thinking" | "tool_progress" => return,
            "text_delta" => {
                let text = event["text"].as_str().unwrap_or_default();
                if let Some(last) = self.events.last_mut().filter(|e| e["type"] == "text_delta")
                    && let Value::String(joined) = &mut last["text"]
                {
                    // Provider replies and the complete saved chat already
                    // have byte limits. Keep the full stream for replay.
                    joined.push_str(text);
                    return;
                }
            }
            "tool_result" if event["show_text"] != true => {
                event["text"] = event["text"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(500)
                    .collect::<String>()
                    .into();
            }
            _ => {}
        }
        self.events.push(event);
    }
    fn summary(&self) -> Value {
        json!({"id":self.id,"title":self.title,"temporary":self.temporary,"created":self.created,"updated":self.updated,"pinned":self.pinned,"requests":self.events.iter().filter(|e|e["type"]=="user").count()})
    }
    fn view(&self) -> Value {
        json!({"ok":true,"id":self.id,"title":self.title,"created":self.created,"model":self.model,"pinned":self.pinned,"temporary":self.temporary,"events":self.events,"context_usage":self.context_usage})
    }
    fn markdown(&self, level: usize) -> String {
        fn turns<'a>(
            items: &'a [Value],
            field: &str,
            bot: &str,
        ) -> Vec<Vec<(&'static str, &'a str)>> {
            let mut turns = vec![];
            for item in items {
                let Some(text) = item["text"].as_str().filter(|s| !s.is_empty()) else {
                    continue;
                };
                let user = item[field] == "user";
                if !user && item[field] != bot {
                    continue;
                }
                if user || turns.is_empty() {
                    turns.push(vec![]);
                }
                turns
                    .last_mut()
                    .unwrap()
                    .push((if user { "You" } else { "Happy Bot" }, text));
            }
            turns
        }
        let mut full = turns(&self.messages, "role", "assistant");
        let shown = turns(&self.events, "type", "text_delta");
        full.resize_with(full.len().max(shown.len()), Vec::new);
        for (a, b) in full.iter_mut().zip(shown) {
            a.extend(b.into_iter().skip(a.len()));
        }
        let heading = "#".repeat(level);
        let name = self.title.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut output = format!(
            "{heading} {}",
            if name.is_empty() {
                "Untitled conversation"
            } else {
                &name
            }
        );
        for (speaker, text) in full.into_iter().flatten() {
            output.push_str(&format!("\n\n{heading}# {speaker}\n\n{text}"));
        }
        output.push('\n');
        output
    }
}

struct Active {
    cancel: Arc<Notify>,
    discard: bool,
    ephemeral: bool,
    temporary: bool,
    pin: Option<bool>,
}
// Search needs titles and timestamps. Keep only those fields for stored
// conversations, and invalidate the entry on edit, replacement or deletion.
fn stamp(file: &Path) -> Option<Stamp> {
    disk::stamp(file).filter(Stamp::is_file)
}
struct Retention {
    enabled: bool,
    cutoff: f64,
}
impl Retention {
    fn new(days: i64) -> Self {
        Self {
            enabled: days > 0,
            cutoff: store::now() - days as f64 * 86400.,
        }
    }

    fn expired(&self, updated: f64, pinned: bool) -> bool {
        !self.enabled || (!pinned && updated > 0. && updated < self.cutoff)
    }
}

#[derive(Default)]
struct Index {
    summaries: BTreeMap<String, (Stamp, Value)>,
    memory: BTreeMap<String, Chat>,
    active: BTreeMap<String, Active>,
    watching: BTreeMap<String, (String, Instant)>,
}
#[derive(Default, Clone)]
pub(super) struct Archive(Arc<Mutex<Index>>);

/// Keep the claim tied to the lifetime of the turn, including a failed
/// handoff from the blocking pool. Never release a newer turn with this ID.
pub(super) struct Claim {
    archive: Archive,
    id: String,
    pub cancel: Arc<Notify>,
}
impl Drop for Claim {
    fn drop(&mut self) {
        let mut index = self.archive.0.lock().unwrap_or_else(|e| e.into_inner());
        if index
            .active
            .get(&self.id)
            .is_some_and(|active| Arc::ptr_eq(&self.cancel, &active.cancel))
        {
            index.active.remove(&self.id);
        }
    }
}
impl Index {
    fn free(&self, id: &str) -> Result<()> {
        if self.active.contains_key(id) || self.active.len() >= 12 {
            return Err(Fault::new(
                "busy",
                "A request is still running. Stop it or wait for it to finish.",
            ));
        }
        Ok(())
    }
    fn get(&self, id: &str) -> Result<Chat> {
        if let Some(chat) = self.memory.get(id) {
            return Ok(chat.clone());
        }
        Chat::from_disk(id)
    }
    fn ids(&self) -> Result<BTreeSet<String>> {
        let mut ids = self.stored_ids()?;
        ids.extend(self.memory.keys().cloned());
        Ok(ids)
    }
    fn stored_ids(&self) -> Result<BTreeSet<String>> {
        let mut ids = BTreeSet::new();
        let dir = directory()?;
        if !dir.try_exists().map_err(|_| store::storage())? {
            return Ok(ids);
        }
        for item in fs::read_dir(dir).map_err(|_| store::storage())? {
            let item = item.map_err(|_| store::storage())?;
            if item.file_type().is_ok_and(|f| f.is_file())
                && let Some(id) = item
                    .file_name()
                    .to_str()
                    .and_then(|s| s.strip_suffix(".json"))
                    .filter(|s| valid_id(s))
            {
                ids.insert(id.to_owned());
            }
        }
        Ok(ids)
    }
    fn stored_summary(&mut self, id: &str) -> Option<Value> {
        let file = path(id).ok()?;
        let current = stamp(&file)?;
        if let Some((old, summary)) = self.summaries.get(id)
            && *old == current
        {
            return Some(summary.clone());
        }
        self.summaries.remove(id);
        let summary = Chat::from_disk(id).ok()?.summary();
        if stamp(&file)? != current {
            return None;
        }
        self.summaries
            .insert(id.to_owned(), (current, summary.clone()));
        Some(summary)
    }
    fn summaries(&mut self) -> Result<Vec<Value>> {
        let ids = self.ids()?;
        self.summaries.retain(|k, _| ids.contains(k));
        let mut items: Vec<_> = ids
            .iter()
            .filter_map(|id| match self.memory.get(id) {
                Some(chat) if chat.private_to.is_some() => None,
                Some(chat) => Some(chat.summary()),
                None => self.stored_summary(id),
            })
            .collect();
        items.sort_by(|a, b| {
            b["pinned"]
                .as_bool()
                .cmp(&a["pinned"].as_bool())
                .then_with(|| {
                    b["updated"]
                        .as_f64()
                        .partial_cmp(&a["updated"].as_f64())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        Ok(items)
    }
    fn prune(&mut self, days: i64) -> Result<()> {
        if days <= 0 {
            for active in self.active.values_mut() {
                active.temporary = true;
            }
            // Include unsaved revisions left in memory after a disk error.
            for chat in self.memory.values_mut() {
                chat.temporary = true;
            }
        }
        let retention = Retention::new(days);
        for id in self.ids()? {
            if days > 0 && self.active.contains_key(&id) {
                continue;
            }
            if let Some(summary) = self.stored_summary(&id)
                && let Some(updated) = summary["updated"].as_f64()
                && retention.expired(updated, summary["pinned"] == true)
                && let Some((old, _)) = self.summaries.get(&id)
                && stamp(&path(&id)?).as_ref() == Some(old)
            {
                fs::remove_file(path(&id)?).map_err(|_| store::storage())?;
                self.summaries.remove(&id);
            }
        }
        if days > 0 {
            self.memory
                .retain(|_, c| !retention.expired(c.updated, c.pinned));
        }
        Ok(())
    }
    fn delete(&mut self, chosen: Option<&str>) -> Result {
        let ids = if let Some(id) = chosen {
            BTreeSet::from([id.to_owned()])
        } else {
            let mut ids = self.ids()?;
            ids.extend(self.active.keys().cloned());
            ids
        };
        let mut deleted = 0;
        for id in ids {
            let file = path(&id)?;
            let mut found = false;
            if file.try_exists().map_err(|_| store::storage())? {
                // Never guess that an unrelated or unrecognized record is ours.
                if Chat::from_disk(&id).is_err() {
                    continue;
                }
                fs::remove_file(file).map_err(|_| store::storage())?;
                found = true;
            }
            if let Some(active) = self.active.get_mut(&id) {
                active.discard = true;
                active.cancel.notify_one();
                found = true;
            }
            self.summaries.remove(&id);
            if self.memory.remove(&id).is_some() || found {
                deleted += 1;
            }
        }
        if chosen.is_some() && deleted == 0 {
            return Err(missing());
        }
        Ok(json!({"ok":true,"deleted":deleted}))
    }
    fn export(&mut self, r: &Input) -> Result {
        let dest = Path::new(r.arg("path"));
        if r.flag("all") == !r.arg("id").is_empty()
            || !dest.is_absolute()
            || !dest
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("md"))
            || !dest.parent().is_some_and(Path::is_dir)
        {
            return Err(Fault::invalid(
                "Select one chat or all chats and a local Markdown (.md) destination.",
            ));
        }
        let (count, markdown) = if r.flag("all") {
            let mut summaries = self.summaries()?;
            if summaries.is_empty() {
                return Err(Fault::invalid("There are no conversations to export."));
            }
            summaries.sort_by(|a, b| {
                a["created"]
                    .as_f64()
                    .partial_cmp(&b["created"].as_f64())
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut output = "# Happy Bot conversations\n".to_owned();
            for item in &summaries {
                let chat = self.get(item["id"].as_str().ok_or_else(missing)?)?;
                output.push('\n');
                output.push_str(&chat.markdown(2));
                if output.len() > 128 * 1024 * 1024 {
                    return Err(Fault::failed("Export one conversation at a time."));
                }
            }
            (summaries.len(), output)
        } else {
            (1, self.get(r.arg("id"))?.markdown(1))
        };
        store::replace(dest, markdown.as_bytes())?;
        Ok(json!({"ok":true,"count":count}))
    }
}
impl Archive {
    fn lock(&self) -> Result<MutexGuard<'_, Index>> {
        self.0.lock().map_err(|_| store::storage())
    }
    pub fn retention(&self, days: i64) -> Result<()> {
        // Each store can expire its own records even if the other failed.
        let chats = self.lock().and_then(|mut index| index.prune(days));
        let pictures = sessions::prune(u64::try_from(days).unwrap_or(0));
        chats.and(pictures)
    }
    pub fn get(&self, id: &str) -> Result<Chat> {
        self.lock()?.get(id)
    }
    /// Refuses a request that would have to wait for one that runs.
    pub fn free(&self, id: &str) -> Result<()> {
        self.lock()?.free(id)
    }
    pub fn claim(&self, id: &str, text: &str, ephemeral: bool) -> Result<(Chat, Claim)> {
        let mut index = self.lock()?;
        index.free(id)?;
        let mut chat = if !id.is_empty() && !ephemeral {
            match index.get(id) {
                Ok(c) => c,
                Err(e) if e.code == "not_found" => Chat::new(text)?,
                Err(e) => return Err(e),
            }
        } else {
            Chat::new(text)?
        };
        let cancel = Arc::new(Notify::new());
        if chat.title.is_empty() {
            chat.title = title(text);
        }
        index.active.insert(
            chat.id.clone(),
            Active {
                cancel: cancel.clone(),
                discard: false,
                ephemeral,
                temporary: false,
                pin: None,
            },
        );
        chat.record(json!({"type":"user","text":text}));
        let claim = Claim {
            archive: self.clone(),
            id: chat.id.clone(),
            cancel,
        };
        Ok((chat, claim))
    }
    pub fn finish(&self, mut chat: Chat, days: i64) -> Result<()> {
        let mut index = self.lock()?;
        let Some(active) = index.active.remove(&chat.id) else {
            return Ok(());
        };
        if active.discard || active.ephemeral {
            return Ok(());
        }
        if let Some(pin) = active.pin {
            chat.pinned = pin;
        }
        chat.updated = store::now();
        chat.temporary |= days <= 0 || active.temporary;
        let save = if chat.temporary { Ok(()) } else { chat.save() };
        if chat.temporary || save.is_err() {
            index.memory.insert(chat.id.clone(), chat);
        } else {
            index.memory.remove(&chat.id);
            if let Some(current) = stamp(&path(&chat.id)?) {
                index
                    .summaries
                    .insert(chat.id.clone(), (current, chat.summary()));
            }
        }
        while index.memory.len() > 20 {
            let Some(id) = index
                .memory
                .values()
                .filter(|c| !index.active.contains_key(&c.id))
                .min_by(|a, b| a.updated.total_cmp(&b.updated))
                .map(|c| c.id.clone())
            else {
                break;
            };
            index.memory.remove(&id);
        }
        save?;
        index.prune(days)
    }
    pub fn busy(&self) -> bool {
        self.lock().is_ok_and(|v| !v.active.is_empty())
    }
    pub fn suggestions(&self) -> Result<Vec<Value>> {
        self.lock()?.summaries()
    }
    pub fn watching(&self, id: &str) -> bool {
        self.lock().is_ok_and(|index| {
            index
                .watching
                .values()
                .any(|(shown, t)| shown == id && t.elapsed().as_secs() <= 150)
        })
    }
}
pub(super) fn route(s: &Session, r: &Input) -> Result {
    let mut index = s.archive.lock()?;
    let id = r.arg("id");
    let clear = |index: &mut Index| -> Result {
        let mut deleted = index.delete(None)?;
        s.turns.forget(None);
        s.phones.withdraw("conversation_id", None);
        let pictures = sessions::delete_all()? as u64;
        deleted["deleted"] = (deleted["deleted"].as_u64().unwrap_or(0) + pictures).into();
        s.monitor.icon.conversation_clear()?;
        Ok(deleted)
    };
    let result = match r.path.as_str() {
        "/conversations" => {
            let mut found = index.summaries()?;
            if r.arg("kind") != "chat" {
                found.extend(sessions::summaries());
            }
            found.sort_by(|a, b| {
                b["pinned"]
                    .as_bool()
                    .cmp(&a["pinned"].as_bool())
                    .then_with(|| {
                        b["updated"]
                            .as_f64()
                            .partial_cmp(&a["updated"].as_f64())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
            });
            Ok(json!({"ok":true,"conversations":found.into_iter().take(200).collect::<Vec<_>>()}))
        }
        "/conversation" => Ok(index.get(id)?.view()),
        "/cancel" => {
            let active = index.active.get(r.arg("conversation_id"));
            if let Some(turn) = active {
                s.turns.stopped_here(r.arg("conversation_id"));
                turn.cancel.notify_one();
            }
            Ok(json!({"ok":true,"cancelled":active.is_some()}))
        }
        "/conversations/pin" => {
            let pin = r.flag("pinned");
            let mut chat = match index.get(id) {
                Err(_) if sessions::set_pinned(id, pin) => return Ok(api::ok()),
                found => found?,
            };
            chat.pinned = pin;
            if !chat.temporary && s.settings().value.history_days > 0 {
                chat.save()?;
            }
            if let Some(c) = index.memory.get_mut(id) {
                c.pinned = pin;
            }
            if let Some(a) = index.active.get_mut(id) {
                a.pin = Some(pin);
            }
            Ok(api::ok())
        }
        "/conversations/export" => index.export(r),
        "/conversations/delete" if r.flag("all") => clear(&mut index),
        "/conversations/delete" => match index.delete(Some(id)) {
            Err(_) if sessions::delete(id)? => Ok(json!({"ok":true,"deleted":1})),
            result => {
                s.turns.forget(Some(id));
                s.phones.withdraw("conversation_id", Some(id));
                result
            }
        },
        "/history/clear" if r.body.as_object().is_some_and(|m| m.len() == 1) => match r.arg("kind")
        {
            "conversations" => clear(&mut index),
            "usage" => accounting::clear_past(),
            "activity" => super::permissions::clear(),
            "search" => super::web::clear(s),
            _ => Err(Fault::invalid("Choose one type of saved data to clear.")),
        },
        "/chat/viewing" => {
            let client = r.arg("client");
            let shown = r.arg("conversation");
            if !matches!(client, "app" | "panel") || (!shown.is_empty() && !valid_id(shown)) {
                return Err(Fault::invalid("Give the client and a conversation ID."));
            }
            index
                .watching
                .insert(client.to_owned(), (shown.to_owned(), Instant::now()));
            Ok(api::ok())
        }
        _ => Err(Fault::invalid("Choose a conversation action.")),
    };
    if result.is_ok()
        && matches!(
            r.path.as_str(),
            "/conversations/pin" | "/conversations/delete" | "/history/clear"
        )
    {
        s.turns.conversations_changed();
    }
    result
}
/// Saved conversations in which every word of `text` was said in one message, newest
/// first, each with the place where it was. Stops looking after a few seconds.
pub(super) fn said(s: &Session, text: &str, limit: usize) -> Result {
    let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() || s.settings().value.history_days <= 0 {
        return Ok(json!({"ok":true,"query":text,"available":!words.is_empty(),"hits":[]}));
    }
    let mut chats = s.archive.suggestions()?;
    chats.sort_by(|a, b| {
        b["updated"]
            .as_f64()
            .partial_cmp(&a["updated"].as_f64())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let started = Instant::now();
    let (mut hits, mut cut) = (vec![], false);
    for mut chat in chats {
        if hits.len() == limit || started.elapsed() > SAID_LIMIT {
            cut = true;
            break;
        }
        // Read without the lock, so that a search never holds up an answer.
        let Ok(found) = s.archive.get(chat["id"].as_str().unwrap_or_default()) else {
            continue;
        };
        let place = found.events.iter().find_map(|event| {
            let who = match event["type"].as_str()? {
                "user" => "user",
                "text_delta" => "assistant",
                _ => return None,
            };
            Some((who, excerpt(event["text"].as_str()?, &words)?))
        });
        if let Some((who, snippet)) = place {
            chat["who"] = who.into();
            chat["snippet"] = snippet.into();
            hits.push(chat);
        }
    }
    Ok(json!({"ok":true,"query":text,"available":true,"hits":hits,"cut":cut}))
}
/// The words around the first match, when `text` has all of them.
fn excerpt(text: &str, words: &[String]) -> Option<String> {
    let lower = text.to_lowercase();
    if !words.iter().all(|word| lower.contains(word)) {
        return None;
    }
    // Lowering can change lengths, so count characters up to the match instead of bytes.
    let at = lower[..lower.find(&words[0])?].chars().count();
    let all: Vec<char> = text.chars().collect();
    let from = at.saturating_sub(60).min(all.len());
    let to = (at + 120).min(all.len());
    let part: String = all[from..to].iter().collect();
    let part = part.split_whitespace().collect::<Vec<_>>().join(" ");
    let (before, after) = (
        if from > 0 { "…" } else { "" },
        if to < all.len() { "…" } else { "" },
    );
    Some(format!("{before}{part}{after}"))
}
/// The Markdown of one conversation and a file name for it.
pub(super) fn markdown(s: &Session, id: &str) -> Result {
    let chat = s.archive.get(id)?;
    Ok(json!({"ok":true,"title":chat.title,"markdown":chat.markdown(1)}))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dropping_an_unfinished_turn_releases_its_claim() {
        let archive = Archive::default();
        let (_, claim) = archive.claim("", "interrupted", true).unwrap();
        assert!(archive.busy());
        drop(claim);
        assert!(!archive.busy());
    }
    #[test]
    fn replay_joins_text_and_skips_progress_and_provider_history() {
        let mut chat = Chat::new(&"🦀".repeat(82)).unwrap();
        assert_eq!(chat.title.chars().count(), 80);
        assert!(chat.title.ends_with('…'));
        chat.messages.push(json!({"role":"tool","text":"private"}));
        for e in [
            json!({"type":"user","text":"Hi"}),
            json!({"type":"text_delta","text":"A"}),
            json!({"type":"thinking"}),
            json!({"type":"text_delta","text":"B"}),
            json!({"type":"tool_progress"}),
            json!({"type":"context_usage","used":40}),
        ] {
            chat.record(e)
        }
        assert_eq!(chat.events.len(), 2);
        assert_eq!(chat.events[1]["text"], "AB");
        assert_eq!(chat.context_usage["used"], 40);
        assert!(!chat.view().to_string().contains("private"));
        assert!(chat.markdown(1).ends_with("## Happy Bot\n\nAB\n"));
        for bad in ["../test", "a", "/etc/passwd", "foo.json"] {
            assert!(!valid_id(bad));
        }
    }
}
