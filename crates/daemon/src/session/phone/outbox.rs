//! What waits to be told to each phone: finished answers, approvals, reminders,
//! alerts, nudges and routine results.
//!
//! `Hub::tell` adds an item for every phone that asked for its kind. The phone fetches
//! items over the link and reports them done; until then they stay, across restarts,
//! until they expire. `push` wakes a phone that is not listening. The file
//! `phones/outbox.json` is private to the user. Items of chats that must leave nothing
//! behind carry no text and stay in memory.
//!
//! One lock guards the list, for memory and one small file write.
use super::{Hub, files, lock, store};
use crate::session::api::{Fault, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Duration};

/// Every kind a phone can ask for. The phone has a switch for each. The one kind that is
/// not listed is `call`: something for the phone to do (`calls`), never shown to anybody.
pub(in crate::session) const KINDS: [&str; 8] = [
    "answer", "approval", "reminder", "alarm", "alert", "nudge", "routine", "briefing",
];
const MAX_ITEMS: usize = 100;
const MAX_TEXT: usize = 4000;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Item {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub text: String,
    pub at: f64,
    pub expires: f64,
    /// Not shown or pushed before this time.
    #[serde(default)]
    pub due: f64,
    /// What to open: `conversation_id`, `turn` or `approval`. For a `call`, its id.
    #[serde(default)]
    pub data: Value,
    #[serde(skip)]
    pub volatile: bool,
    /// How often and when the wake-up was sent.
    #[serde(skip)]
    pub tries: u32,
    #[serde(skip)]
    pub next_try: f64,
}
/// A message on its way to the phones.
#[derive(Default)]
pub(in crate::session) struct News {
    pub kind: &'static str,
    pub title: String,
    pub text: String,
    pub data: Value,
    /// Seconds to wait first, for something that may settle by itself.
    pub delay: f64,
    /// Keep no text, and nothing on disk.
    pub private: bool,
    /// Only for this phone.
    pub only: Option<String>,
}
#[derive(Default)]
pub(super) struct Outbox {
    loaded: bool,
    pub waiting: BTreeMap<String, Vec<Item>>,
}
fn path() -> std::path::PathBuf {
    store::folder().join("outbox.json")
}
/// How long an item is worth telling, in seconds.
fn lifetime(kind: &str) -> f64 {
    match kind {
        "call" => 120.,
        "approval" => 300.,
        "alarm" => 3600.,
        "nudge" | "alert" => 12. * 3600.,
        _ => 3. * 86400.,
    }
}
impl Outbox {
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        // A damaged file loses notifications, not conversations: start again.
        if let Ok(value) = files::json(&path(), Value::Null)
            && let Ok(waiting) = serde_json::from_value(value["phones"].clone())
        {
            self.waiting = waiting;
        }
    }
    fn clean(&mut self, now: f64) {
        for items in self.waiting.values_mut() {
            items.retain(|i| i.expires > now);
            let extra = items.len().saturating_sub(MAX_ITEMS);
            items.drain(..extra);
        }
        self.waiting.retain(|_, items| !items.is_empty());
    }
    fn next_due(&self, phone: &str, now: f64) -> Option<Duration> {
        let held = self.waiting.get(phone)?.iter().filter(|i| i.due > now);
        let next = held.map(|i| i.due - now).min_by(f64::total_cmp)?;
        // Rounding must not wake the reader a moment too early.
        Some(Duration::from_secs_f64(next) + Duration::from_millis(20))
    }
    fn save(&self) {
        let kept: BTreeMap<_, Vec<_>> = self
            .waiting
            .iter()
            .map(|(phone, items)| (phone, items.iter().filter(|i| !i.volatile).collect()))
            .collect();
        // The items stay in memory when the disk is full.
        let _ = files::save(&path(), &json!({"phones":kept}));
    }
}
impl Hub {
    /// Queues news for the phones that want its kind.
    pub fn tell(&self, news: News) {
        let Ok(book) = self.book() else {
            return;
        };
        let now = files::now();
        let phones: Vec<_> = book
            .phones
            .iter()
            .filter(|p| news.only.as_ref().is_none_or(|id| *id == p.id))
            .filter(|p| {
                // Work for the phone itself is no notification, so it has no switch there.
                news.kind == "call" || p.notify.kinds.iter().any(|k| k == news.kind)
            })
            .collect();
        if !book.enabled || phones.is_empty() {
            return;
        }
        let mut outbox = lock(&self.outbox);
        outbox.load();
        for phone in phones {
            let Ok(id) = files::random_id() else { continue };
            let text = if news.private { "" } else { &news.text };
            outbox
                .waiting
                .entry(phone.id.clone())
                .or_default()
                .push(Item {
                    id,
                    kind: news.kind.into(),
                    title: news.title.chars().take(200).collect(),
                    text: text.chars().take(MAX_TEXT).collect(),
                    at: now,
                    expires: now + lifetime(news.kind),
                    due: now + news.delay,
                    data: news.data.clone(),
                    volatile: news.private || news.kind == "approval",
                    tries: 0,
                    next_try: 0.,
                });
        }
        outbox.clean(now);
        outbox.save();
        drop(outbox);
        self.changed();
    }
    /// Takes back what no longer needs an answer or has been deleted: items whose data
    /// has this value, or any value, under `key`.
    pub fn withdraw(&self, key: &str, value: Option<&str>) {
        let mut outbox = lock(&self.outbox);
        outbox.load();
        let mut any = false;
        for items in outbox.waiting.values_mut() {
            let before = items.len();
            items.retain(|i| match value {
                Some(value) => i.data[key] != value,
                None => i.data[key].is_null(),
            });
            any |= items.len() != before;
        }
        if any {
            outbox.save();
            drop(outbox);
            self.changed();
        }
    }
    /// The items that are due for this phone, oldest first.
    pub(super) fn waiting(&self, phone: &str) -> Vec<Item> {
        let now = files::now();
        let mut outbox = lock(&self.outbox);
        outbox.load();
        outbox
            .waiting
            .get(phone)
            .into_iter()
            .flatten()
            .filter(|i| i.due <= now && i.expires > now)
            .cloned()
            .collect()
    }
    /// How long until the next item that is held back for this phone becomes due.
    pub(super) fn next_due(&self, phone: &str) -> Option<Duration> {
        let mut outbox = lock(&self.outbox);
        outbox.load();
        outbox.next_due(phone, files::now())
    }
    pub(super) fn done(&self, phone: &str, ids: &Value) -> Result<()> {
        let ids: Vec<&str> = ids
            .as_array()
            .filter(|l| l.len() <= MAX_ITEMS)
            .ok_or_else(|| Fault::invalid("Give the ids as a list."))?
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let mut outbox = lock(&self.outbox);
        outbox.load();
        if let Some(items) = outbox.waiting.get_mut(phone) {
            items.retain(|i| !ids.contains(&i.id.as_str()));
        }
        outbox.clean(files::now());
        outbox.save();
        drop(outbox);
        self.changed();
        Ok(())
    }
    /// Drops what waits for a removed phone.
    pub(super) fn drop_outbox(&self, phone: &str) {
        let mut outbox = lock(&self.outbox);
        outbox.load();
        if outbox.waiting.remove(phone).is_some() {
            outbox.save();
        }
    }
    /// Seconds until an item for one of these phones may be pushed next.
    pub(super) fn next_push(&self, phones: &[String]) -> Option<f64> {
        let now = files::now();
        let mut outbox = lock(&self.outbox);
        outbox.load();
        phones
            .iter()
            .filter_map(|phone| outbox.waiting.get(phone))
            .flatten()
            .filter(|i| i.expires > now && i.next_try.is_finite())
            .map(|i| (i.due.max(i.next_try) - now).max(0.))
            .min_by(f64::total_cmp)
    }
}
pub(super) fn view(items: &[Item]) -> Value {
    items
        .iter()
        .map(|i| json!({"id":i.id,"kind":i.kind,"title":i.title,"text":i.text,"at":i.at,"expires":i.expires,"data":i.data}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_feed_wakes_for_the_next_item_that_is_held_back() {
        let item = |due: f64| Item {
            id: String::new(),
            kind: "approval".into(),
            title: String::new(),
            text: String::new(),
            at: 100.,
            expires: 500.,
            due,
            data: Value::Null,
            volatile: true,
            tries: 0,
            next_try: 0.,
        };
        let outbox = Outbox {
            loaded: true,
            waiting: [("a".into(), vec![item(100.), item(130.), item(115.)])].into(),
        };
        let next = |now| outbox.next_due("a", now).map(|d| d.as_secs());
        assert_eq!(next(100.), Some(15));
        assert_eq!(next(115.), Some(15));
        assert_eq!(next(130.), None);
        assert_eq!(outbox.next_due("b", 100.), None);
    }
}
