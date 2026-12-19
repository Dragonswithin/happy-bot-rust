//! The sounds a chat turn plays as its events go out (`ask_stream.stream_ask`'s
//! `deliver` and `_completion_sound`):
//! - `attention` when an approval is needed (not for a background request)
//!   or a question with buttons waits for the user;
//! - `error` for an error;
//! - when the turn ends, `error` for a step limit or a failed or skipped
//!   action, `background` for a finished background request, `complete` for
//!   an answer that took longer than `agent.notify_after_seconds` (60 when
//!   unset). A declined approval sounds only for a background request, and
//!   nothing sounds while a question waits for an answer.
//!
//! An ephemeral request plays nothing. Sounds follow the user's sound
//! settings (`sounds::cue`) and play on their own task, so the stream never
//! waits for one.
use super::super::sounds;
use happy_bot_core::schema::Ui;
use serde_json::Value;
use std::{collections::BTreeMap, time::Instant};

pub(super) struct Cues {
    pub on: bool,
    pub background: bool,
    pub started: Instant,
    /// Seconds after which a finished answer plays `complete`.
    pub threshold: u64,
    awaiting_answer: bool,
}
impl Cues {
    pub fn new(on: bool, background: bool, notify_after_seconds: i64) -> Self {
        Self {
            on,
            background,
            started: Instant::now(),
            threshold: if notify_after_seconds > 0 {
                notify_after_seconds as u64
            } else {
                60
            },
            awaiting_answer: false,
        }
    }
    /// The sound for `event`, if any, as the reference chooses it.
    fn choose(&mut self, event: &Value) -> Option<&'static str> {
        if !self.on {
            return None;
        }
        match event["type"].as_str()? {
            "approval_required" if !self.background => Some("attention"),
            "tool_result" => {
                let card = &event["card"];
                (card["kind"] == "choices" && card["follow_up"] != true).then(|| {
                    self.awaiting_answer = true;
                    "attention"
                })
            }
            "error" => Some("error"),
            "done" if !self.awaiting_answer => self.completion(event),
            _ => None,
        }
    }
    fn completion(&self, event: &Value) -> Option<&'static str> {
        let stop = event["stop"].as_str().unwrap_or_default();
        if stop == "cancelled" {
            return None;
        }
        // A successful retry replaces the earlier failure of the same action.
        let outcomes = event["actions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| {
                (
                    a["summary"].as_str().unwrap_or_default(),
                    a["outcome"].as_str().unwrap_or_default(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        if stop == "step_limit"
            || outcomes
                .values()
                .any(|o| matches!(*o, "failed" | "not_run"))
        {
            return Some("error");
        }
        if outcomes.values().any(|o| *o == "declined") {
            return self.background.then_some("error");
        }
        if stop != "answered" {
            return None;
        }
        if self.background {
            return Some("background");
        }
        (self.started.elapsed().as_secs() > self.threshold).then_some("complete")
    }
    /// Play the sound for `event`, if it has one.
    pub fn after(&mut self, ui: &Ui, event: &Value) {
        if let Some(cue) = self.choose(event) {
            let ui = ui.clone();
            tokio::spawn(async move { sounds::cue(&ui, cue).await });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sounds_follow_the_reference() {
        let mut cues = Cues::new(true, false, 0);
        assert_eq!(
            cues.choose(&json!({"type":"approval_required"})),
            Some("attention")
        );
        assert_eq!(cues.choose(&json!({"type":"error"})), Some("error"));
        let done = json!({"type":"done","stop":"answered","actions":[{"summary":"a","outcome":"failed"},{"summary":"a","outcome":"done"}]});
        assert_eq!(
            cues.choose(&done),
            None,
            "a quick answer is quiet; the retry succeeded"
        );
        let failed = json!({"type":"done","stop":"answered","actions":[{"summary":"b","outcome":"not_run"}]});
        assert_eq!(cues.choose(&failed), Some("error"));
        let mut background = Cues::new(true, true, 0);
        assert_eq!(
            background.choose(&json!({"type":"approval_required"})),
            None
        );
        assert_eq!(
            background.choose(&json!({"type":"done","stop":"answered","actions":[]})),
            Some("background")
        );
        let mut asked = Cues::new(true, false, 0);
        asked.choose(&json!({"type":"tool_result","card":{"kind":"choices","follow_up":false}}));
        assert_eq!(asked.choose(&failed), None);
        let mut quiet = Cues::new(false, false, 0);
        assert_eq!(quiet.choose(&json!({"type":"error"})), None);
    }
}
