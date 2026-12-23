//! Chats that were held somewhere else and are handed to this computer afterwards.
//!
//! A paired phone may ask a model provider of its own while no path reaches the
//! computer (`phone::handover`, and "A chat that the phone held by itself" in the phone
//! app's link contract). `Archive::keep_held` turns such a chat into an ordinary saved
//! conversation: a notice first that says where it was held, then every question and
//! answer as the events and the messages of turns that ran here. The lists, the search,
//! the export and the next question therefore treat it like any other chat.
//!
//! The id comes from the sender and its request (`id`), so a handover that arrives twice
//! is one conversation, also when the first reply or the request ledger was lost. A chat
//! that is here already is never written again. Nothing here contacts a model. Blocking:
//! one small file write under the archive's lock.
use super::{Archive, Chat, Result, path, stamp, store, title};
use serde_json::{Value, json};

/// One question or answer of a chat that was held elsewhere.
pub(in crate::session) struct Entry {
    /// The person wrote it. Otherwise the model did.
    pub user: bool,
    pub text: String,
    /// When it was written, in Unix seconds.
    pub at: f64,
}

/// A chat as it arrives.
pub(in crate::session) struct Held {
    /// Who sends it and the sender's own id for the request.
    pub key: String,
    pub title: String,
    /// When it began, in Unix seconds.
    pub started: f64,
    /// The provider's name for the model that answered.
    pub model: String,
    /// Where it was held, as a sentence for the person.
    pub notice: String,
    pub entries: Vec<Entry>,
}

/// The conversation that a handover with this key becomes.
fn id(key: &str) -> String {
    store::hash(format!("held chat\n{key}").as_bytes())[..32].to_owned()
}
/// A time that a chat can carry: not negative and not in the future.
fn past(time: f64, now: f64) -> f64 {
    if time.is_finite() {
        time.clamp(0., now)
    } else {
        now
    }
}

impl Chat {
    fn held(held: Held, now: f64) -> Self {
        let first = held.entries.first().map_or("", |e| e.text.as_str());
        let name = match title(&held.title) {
            empty if empty.is_empty() => title(first),
            given => given,
        };
        let started = if held.started.is_finite() && held.started > 0. {
            held.started.min(now)
        } else {
            held.entries.first().map_or(now, |e| past(e.at, now))
        };
        let mut chat = Self {
            version: 1,
            id: id(&held.key),
            title: name,
            created: started,
            // It arrived now. An older time could let the retention delete it at once.
            updated: now,
            pinned: false,
            model: held.model.clone(),
            workspace: String::new(),
            messages: vec![],
            events: vec![json!({"type":"notice","message":held.notice})],
            context_usage: Value::Null,
            temporary: false,
            private_to: None,
            other: Default::default(),
        };
        let done = json!({"type":"done","stop":"answered","model":held.model});
        let mut answering = false;
        for entry in held.entries {
            if entry.user {
                if answering {
                    chat.events.push(done.clone());
                }
                chat.events.push(json!({"type":"user","text":entry.text}));
                let sent = past(entry.at, now);
                chat.messages
                    .push(json!({"role":"user","text":entry.text,"sent":sent}));
            } else if answering
                && let Some(Value::String(shown)) = chat.events.last_mut().map(|e| &mut e["text"])
                && let Some(Value::String(said)) = chat.messages.last_mut().map(|m| &mut m["text"])
            {
                // Two answers in a row are one reply, as a turn here would have saved it.
                for text in [shown, said] {
                    text.push_str("\n\n");
                    text.push_str(&entry.text);
                }
            } else {
                chat.events
                    .push(json!({"type":"text_delta","text":entry.text}));
                chat.messages
                    .push(json!({"role":"assistant","text":entry.text}));
            }
            answering = !entry.user;
        }
        if answering {
            chat.events.push(done);
        }
        chat
    }
}

impl Archive {
    /// Saves a chat that was held elsewhere and returns its id. A chat that is here
    /// already stays as it is. The caller has checked that chats are saved at all.
    pub(in crate::session) fn keep_held(&self, held: Held) -> Result<String> {
        let chat = Chat::held(held, store::now());
        let file = path(&chat.id)?;
        let mut index = self.lock()?;
        if file.try_exists().map_err(|_| store::storage())? {
            return Ok(chat.id);
        }
        chat.save()?;
        if let Some(current) = stamp(&file) {
            index
                .summaries
                .insert(chat.id.clone(), (current, chat.summary()));
        }
        Ok(chat.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(user: bool, text: &str, at: f64) -> Entry {
        Entry {
            user,
            text: text.into(),
            at,
        }
    }
    fn held(entries: Vec<Entry>) -> Held {
        Held {
            key: "phone\nrequest-1".into(),
            title: " Lakes \n of Slovenia ".into(),
            started: 1000.,
            model: "small-model".into(),
            notice: "Held on a phone.".into(),
            entries,
        }
    }

    #[test]
    fn a_held_chat_reads_like_one_that_ran_here() {
        let chat = Chat::held(
            held(vec![
                entry(true, "Name a lake", 1001.),
                entry(false, "Bohinj", 1002.),
                entry(false, "It is in the Julian Alps.", 1003.),
                entry(true, "And a hill", 5000.),
                entry(true, "Are you there?", 5001.),
            ]),
            2000.,
        );
        assert_eq!(
            (chat.title.as_str(), chat.created, chat.updated),
            ("Lakes of Slovenia", 1000., 2000.)
        );
        let kinds: Vec<_> = chat
            .events
            .iter()
            .map(|e| e["type"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            ["notice", "user", "text_delta", "done", "user", "user"]
        );
        assert_eq!(
            chat.events[2]["text"],
            "Bohinj\n\nIt is in the Julian Alps."
        );
        assert_eq!(chat.messages.len(), 4);
        assert_eq!(chat.messages[1]["text"], chat.events[2]["text"]);
        // A clock that runs ahead cannot put a question into the future.
        assert_eq!(chat.messages[2]["sent"], 2000.);
        assert_eq!(chat.previous_model(), "small-model");
        assert_eq!(chat.summary()["requests"], 3);
        assert!(
            chat.markdown(1)
                .contains("## Happy Bot\n\nBohinj\n\nIt is in")
        );
        chat.validate(&chat.id).unwrap();
    }

    #[test]
    fn the_id_follows_the_request_and_a_missing_title_or_start_is_found() {
        let mut other = held(vec![entry(true, "  What is  the time? ", 40.)]);
        other.key = "phone\nrequest-2".into();
        other.title = " \n".into();
        other.started = f64::NAN;
        let chat = Chat::held(other, 100.);
        assert_eq!(
            (chat.title.as_str(), chat.created),
            ("What is the time?", 40.)
        );
        assert_eq!(chat.id.len(), 32);
        let first = Chat::held(held(vec![entry(true, "Hi", 1.)]), 5.);
        assert_ne!(first.id, chat.id);
        assert_eq!(first.id, Chat::held(held(vec![]), 9.).id);
        assert_eq!(Chat::held(held(vec![]), 9.).events.len(), 1);
    }
}
