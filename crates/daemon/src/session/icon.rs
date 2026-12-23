//! What the mascot and the search field show, shared between the app and Plasma.
//!
//! `Activity` holds the current cues: the computer's state, open nudges, a
//! running dictation and when searches or conversations were cleared. Clients
//! long-poll changes, so an idle desktop does not start a new Qt client on
//! every sample. `system::activity` measures the computer and publishes here.
use super::{
    Session,
    api::{self, Fault, Input, Result},
    platform, store, web,
};
use happy_bot_core::schema::Ui;
use serde_json::{Value, json};
use std::{sync::Mutex, time::Duration};
use tokio::sync::watch;

/// The states of the computer that the mascot shows.
pub(super) const MOODS: [&str; 6] = [
    "hot",
    "busy",
    "low_memory",
    "downloading",
    "uploading",
    "recording",
];
const KINDS: [&str; 4] = ["battery", "disk", "restart", "updates"];
pub(super) fn enabled(ui: &Ui) -> [bool; 4] {
    [
        ui.nudge_battery,
        ui.nudge_disk,
        ui.nudge_restart,
        ui.nudge_updates,
    ]
    .map(|v| v && ui.mascot_nudges)
}
fn revision(when: f64) -> String {
    if when == 0. {
        String::new()
    } else {
        when.to_string()
    }
}
fn marker() -> std::path::PathBuf {
    platform::runtime_root().join("conversations-cleared-at")
}
pub(super) struct Activity {
    state: watch::Sender<Value>,
    dismissed: Mutex<[bool; 4]>,
}
impl Default for Activity {
    fn default() -> Self {
        let state = json!({"ok":true,"revision":format!("{:.0}",store::now()*1e6),
            "hot":false,"busy":false,"low_memory":false,"downloading":false,"uploading":false,
            "recording":false,"nudges":[],"search_clear_revision":"","conversation_clear_revision":""});
        Self {
            state: watch::channel(state).0,
            dismissed: Mutex::default(),
        }
    }
}
impl Activity {
    pub fn start(&self) {
        let chats = store::json(&marker(), Value::Null)
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or_default();
        self.publish(json!({"search_clear_revision":revision(web::revision()),"conversation_clear_revision":revision(chats)}))
    }
    pub fn conversation_clear(&self) -> Result<()> {
        let now = store::now();
        self.publish(json!({"conversation_clear_revision":revision(now)}));
        store::save(&marker(), &json!(now))
    }
    pub fn publish(&self, changes: Value) {
        self.state.send_if_modified(move |state| {
            let Some(map) = changes.as_object() else {
                return false;
            };
            if map.iter().all(|(k, v)| state[k] == *v) {
                return false;
            }
            for (k, v) in map {
                state[k] = v.clone()
            }
            state["revision"] = state["revision"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or_default()
                .wrapping_add(1)
                .to_string()
                .into();
            true
        });
    }
    /// The current cues, without waiting for a change.
    pub fn now(&self) -> Value {
        self.state.borrow().clone()
    }
    async fn wait(&self, seen: &str) -> Result {
        let mut rx = self.state.subscribe();
        if rx.borrow_and_update()["revision"] == seen {
            let _ = tokio::time::timeout(Duration::from_secs(24), rx.changed()).await;
        }
        let result = rx.borrow_and_update().clone();
        Ok(result)
    }
    fn hide(&self, kind: &str) -> Result {
        let pos = KINDS
            .iter()
            .position(|k| *k == kind)
            .ok_or_else(|| Fault::invalid("Choose a known desktop cue."))?;
        let mut hidden = self.dismissed.lock().map_err(|_| store::storage())?;
        let mut current = self.state.borrow()["nudges"].clone();
        if let Some(list) = current.as_array_mut()
            && list.iter().any(|item| item == kind)
        {
            hidden[pos] = true;
            list.retain(|item| item != kind);
            self.publish(json!({"nudges":list}))
        }
        Ok(api::ok())
    }
    /// Show the nudges whose condition holds. `None` means it is not known. Returns
    /// the ones that were not shown before.
    pub fn nudges(&self, ui: &Ui, conditions: [Option<bool>; 4]) -> Vec<&'static str> {
        let available = enabled(ui);
        let Ok(mut hidden) = self.dismissed.lock() else {
            return vec![];
        };
        let before = self.state.borrow()["nudges"].clone();
        let mut items = Vec::new();
        for (i, kind) in KINDS.iter().enumerate() {
            if conditions[i] == Some(false) {
                hidden[i] = false
            }
            if conditions[i] == Some(true) && available[i] && !hidden[i] {
                items.push(*kind)
            }
        }
        self.publish(json!({"nudges":items}));
        items.retain(|kind| {
            !before
                .as_array()
                .is_some_and(|l| l.iter().any(|k| k == kind))
        });
        items
    }
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    if r.path == "/icon/activity" {
        s.monitor.icon.wait(r.arg("seen")).await
    } else {
        s.monitor.icon.hide(r.arg("kind"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn dismissal_survives_unknown_until_condition_clears() {
        let icon = Activity::default();
        let ui = Ui::default();
        let check = |value| icon.nudges(&ui, [value, None, None, None]);
        check(Some(true));
        assert_eq!(icon.wait("").await.unwrap()["nudges"], json!(["battery"]));
        icon.hide("battery").unwrap();
        check(None);
        check(Some(true));
        assert_eq!(icon.wait("").await.unwrap()["nudges"], json!([]));
        check(Some(false));
        check(Some(true));
        assert_eq!(icon.wait("").await.unwrap()["nudges"], json!(["battery"]))
    }
}
