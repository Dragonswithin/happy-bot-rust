//! What the assistant asks a paired phone to do, while it waits for the answer.
//!
//! `Hub::ask` queues one call for one phone and waits. The state feed tells a phone that
//! is listening, and an outbox item wakes one that sleeps (`push`). The phone reads its
//! calls (`list`), takes one (`begin`) and sends the result (`finish`). A call is given out
//! once: after `begin` it is no longer listed, so a phone that restarted in between cannot
//! ring or write twice. The wait is bounded. `begin` may lengthen it for something that a
//! person has to decide on the phone or a large file.
//!
//! What a phone's app can do, and which of its switches are on, comes from the phone
//! (`offer`) and is kept with the pairing. Calls live in memory only: a restart ends the
//! turn that asked as well. The lock is held for memory only. `provider` puts the
//! assistant's tools on top of this.
use super::{Hub, News, files, lock, routes::Call, store::Phone};
use crate::session::api::{self, Fault, Result};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    sync::{Mutex, PoisonError},
    time::Duration,
};
use tokio::sync::oneshot;

/// Seconds for a phone to wake up, connect and answer.
const WAIT: f64 = 45.;
/// The longest that `begin` may ask for.
const LONGEST: f64 = 600.;
const MAX_WAITING: usize = 16;
/// Everything a phone's app can offer (docs/PHONE.md, "The phone as a tool").
const KINDS: [&str; 16] = [
    "ring",
    "notify",
    "receive",
    "status",
    "notifications",
    "reply",
    "dial",
    "sms",
    "location",
    "photo",
    "alarm",
    "media",
    "quiet",
    "open",
    "contacts",
    "calendar",
];

pub(super) struct Waiting {
    id: String,
    phone: String,
    name: &'static str,
    args: Value,
    until: f64,
    begun: bool,
    reply: Option<oneshot::Sender<Value>>,
}

/// What any phone with the `tools` permission offers now, switched on or not. The list of
/// the assistant's tools is made without a session, so it reads this copy.
static OFFERED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Keeps the copy in step with the record of phones.
pub(super) fn note(book: &super::Book) {
    let phones = book
        .phones
        .iter()
        .filter(|p| book.enabled && p.permissions.tools);
    let now = phones.flat_map(|p| p.offers.keys().cloned()).collect();
    *OFFERED.lock().unwrap_or_else(PoisonError::into_inner) = now;
}
/// Whether some paired phone has this in its app.
pub(in crate::session) fn offered(name: &str) -> bool {
    OFFERED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(name)
}

/// Whether the app on this phone does `kind` now, and if not, why.
pub(super) fn offered_by(phone: &Phone, kind: &str) -> Result<()> {
    match phone.offers.get(kind) {
        Some(true) => Ok(()),
        Some(false) => Err(Fault::denied(format!(
            "This is switched off on {}. It can be switched on there, in Happy Bot's settings under Phone tools.",
            phone.name
        ))),
        None => Err(Fault::failed(format!(
            "The app on {} cannot do that.",
            phone.name
        ))),
    }
}

/// Takes the call off the list however the wait ends, also when the turn is stopped.
struct Taken<'a>(&'a Hub, String);
impl Drop for Taken<'_> {
    fn drop(&mut self) {
        lock(&self.0.calls).retain(|c| c.id != self.1);
        self.0.withdraw("call", Some(&self.1));
        self.0.changed();
    }
}

impl Hub {
    /// The phones that the assistant may use, in the order they were paired.
    pub(super) fn helpers(&self) -> Vec<Phone> {
        let Ok(book) = self.book() else {
            return vec![];
        };
        if !book.enabled || book.paused() {
            return vec![];
        }
        let mut phones = book.phones;
        phones.retain(|p| p.permissions.tools && !p.offers.is_empty());
        phones
    }
    /// Has `phone` do one thing and returns its answer.
    pub(super) async fn ask(
        &self,
        phone: &Phone,
        name: &'static str,
        args: Value,
    ) -> Result<Value> {
        self.ask_within(phone, name, args, WAIT).await
    }
    pub(super) async fn ask_within(
        &self,
        phone: &Phone,
        name: &'static str,
        args: Value,
        wait: f64,
    ) -> Result<Value> {
        offered_by(phone, name)?;
        let id = files::random_id()?;
        let (send, mut answer) = oneshot::channel();
        {
            let mut calls = lock(&self.calls);
            if calls.iter().filter(|c| c.phone == phone.id).count() >= MAX_WAITING {
                return Err(Fault::new("busy", "The phone has too much to do already."));
            }
            calls.push(Waiting {
                id: id.clone(),
                phone: phone.id.clone(),
                name,
                args,
                until: files::now() + wait,
                begun: false,
                reply: Some(send),
            });
        }
        let taken = Taken(self, id);
        // Says that something waits, and nothing about what: the phone asks for that itself.
        self.tell(News {
            kind: "call",
            data: json!({"call":taken.1}),
            private: true,
            only: Some(phone.id.clone()),
            ..Default::default()
        });
        self.changed();
        loop {
            let (left, begun) = lock(&self.calls)
                .iter()
                .find(|c| c.id == taken.1)
                .map_or((0., false), |c| (c.until - files::now(), c.begun));
            if left <= 0. {
                return Err(Fault::new(
                    "timeout",
                    if begun {
                        format!(
                            "{} began, but no result came back. It may have done it.",
                            phone.name
                        )
                    } else {
                        format!(
                            "{} did not answer. It may be switched off or without a connection. Nothing was done there.",
                            phone.name
                        )
                    },
                ));
            }
            tokio::select! {
                reply = &mut answer => return read(&phone.name, reply.unwrap_or_default()),
                () = tokio::time::sleep(Duration::from_secs_f64(left)) => {}
            }
        }
    }
    /// The ids of what waits for this phone, for its state feed.
    pub(super) fn calls_for(&self, phone: &Phone) -> Vec<String> {
        open(&lock(&self.calls), phone)
            .map(|c| c.id.clone())
            .collect()
    }
}
fn open<'a>(calls: &'a [Waiting], phone: &'a Phone) -> impl Iterator<Item = &'a Waiting> {
    let now = files::now();
    calls.iter().filter(move |c| {
        phone.permissions.tools && c.phone == phone.id && !c.begun && c.until > now
    })
}
/// The phone's answer, or why it did not do it, in words for the assistant.
fn read(phone: &str, reply: Value) -> Result<Value> {
    if reply["ok"] == true {
        return Ok(reply);
    }
    let why: String = reply["message"]
        .as_str()
        .unwrap_or("It did not say why.")
        .chars()
        .take(300)
        .collect();
    Err(match reply["code"].as_str() {
        Some("off") => Fault::denied(format!("This is switched off on {phone}. {why}")),
        Some("declined") => Fault::denied(format!("Somebody said no to this on {phone}. {why}")),
        _ => Fault::failed(format!("{phone} could not do it: {why}")),
    })
}
fn gone() -> Fault {
    Fault::missing("The computer no longer waits for that.")
}

/// `POST /v1/tools` `{tools}`: what the app can do, each with its switch.
pub(super) fn offer(hub: &Hub, phone: &Phone, call: &Call) -> Result {
    let wanted = call.body["tools"]
        .as_object()
        .ok_or_else(|| Fault::invalid("Give the tools as an object."))?;
    let offers = wanted
        .iter()
        .filter(|(name, _)| KINDS.contains(&name.as_str()))
        .filter_map(|(name, on)| Some((name.clone(), on.as_bool()?)))
        .collect();
    if phone.offers != offers {
        hub.edit(|book| {
            book.by_id(&phone.id)?.offers = offers;
            Ok(())
        })?;
    }
    Ok(json!({"ok":true,"allowed":phone.permissions.tools}))
}
/// `GET /v1/calls`.
pub(super) fn list(hub: &Hub, phone: &Phone) -> Value {
    let calls: Vec<_> = open(&lock(&hub.calls), phone)
        .map(|c| json!({"id":c.id,"name":c.name,"args":c.args,"expires":c.until}))
        .collect();
    json!({"ok":true,"calls":calls})
}
/// `POST /v1/calls/ID/begin` `{seconds?}`: gives the call to the phone, once.
pub(super) fn begin(hub: &Hub, phone: &Phone, id: &str, call: &Call) -> Result {
    let mut calls = lock(&hub.calls);
    let now = files::now();
    let waiting = calls
        .iter_mut()
        .find(|c| c.id == id && c.phone == phone.id && !c.begun && c.until > now)
        .ok_or_else(gone)?;
    waiting.begun = true;
    if let Some(seconds) = call.body["seconds"].as_f64() {
        waiting.until = waiting.until.max(now + seconds.clamp(1., LONGEST));
    }
    drop(calls);
    hub.changed();
    Ok(api::ok())
}
/// `POST /v1/calls/ID` with the result: `{ok: true, …}` or `{ok: false, code, message}`.
pub(super) fn finish(hub: &Hub, phone: &Phone, id: &str, call: &Call) -> Result {
    let mut calls = lock(&hub.calls);
    let reply = calls
        .iter_mut()
        .find(|c| c.id == id && c.phone == phone.id && c.begun)
        .and_then(|c| c.reply.take())
        .ok_or_else(gone)?;
    drop(calls);
    reply.send(call.body.clone()).map_err(|_| gone())?;
    Ok(api::ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(on: bool) -> Phone {
        let mut phone = Phone::pretend("calls");
        phone.offers = [("ring".to_owned(), on)].into();
        phone
    }

    #[tokio::test]
    async fn a_silent_phone_ends_the_wait_and_leaves_nothing_behind() {
        let hub = Hub::default();
        let phone = phone(true);
        let why = hub
            .ask_within(&phone, "ring", json!({}), 0.05)
            .await
            .unwrap_err();
        assert!(why.message.contains("did not answer"), "{}", why.message);
        assert!(lock(&hub.calls).is_empty());
    }

    #[tokio::test]
    async fn a_call_is_given_out_once_and_may_take_longer() {
        let hub = Hub::default();
        let phone = phone(true);
        let work = async {
            tokio::task::yield_now().await;
            let id = hub.calls_for(&phone).remove(0);
            begin(&hub, &phone, &id, &Call::post(json!({"seconds":5}))).unwrap();
            assert!(hub.calls_for(&phone).is_empty());
            assert!(begin(&hub, &phone, &id, &Call::post(json!({}))).is_err());
            let other = Phone::pretend("other");
            assert!(finish(&hub, &other, &id, &Call::post(json!({"ok":true}))).is_err());
            tokio::time::sleep(Duration::from_millis(300)).await;
            finish(
                &hub,
                &phone,
                &id,
                &Call::post(json!({"ok":true,"battery":80})),
            )
            .unwrap();
        };
        let (reply, ()) = tokio::join!(hub.ask_within(&phone, "ring", json!({}), 0.2), work);
        assert_eq!(reply.unwrap()["battery"], 80);
    }

    #[tokio::test]
    async fn a_switch_on_the_phone_and_a_no_are_said_plainly() {
        let hub = Hub::default();
        let off = hub.ask(&phone(false), "ring", json!({})).await.unwrap_err();
        assert!(off.message.contains("switched off on Test phone"));
        let none = hub.ask(&phone(true), "sms", json!({})).await.unwrap_err();
        assert!(none.message.contains("cannot do that"));
        let no = read(
            "Test phone",
            json!({"ok":false,"code":"declined","message":""}),
        );
        assert!(no.unwrap_err().message.contains("said no"));
    }
}
