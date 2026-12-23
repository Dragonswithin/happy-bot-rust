//! Phone access: paired phones reach this session over an encrypted link.
//!
//! `Hub` owns the switch, the paired phones (`store`), the open pairing (`pairing`)
//! and who is connected. `run` keeps the listener and the announcement in step with
//! the switch for the life of the session. `routes` is everything a phone may call and
//! `desk` everything the computer's own clients may call. The rules are in
//! docs/PHONE.md, the wire format in the phone app's link contract. `away` and `relay`
//! are the ways in from outside the home network. `calls` and `provider` go the other
//! way: what the assistant has a phone do. `no_desktop` is what a phone is told while
//! this Happy Bot runs without a desktop.
//!
//! Locks are held for memory and one small file write only, never across an await.
//! Every change bumps `changes`, which wakes the listener, open connections (so that a
//! removed phone is cut off at once) and the Settings page.
mod announce;
mod ask_here;
mod away;
mod calls;
mod chat;
mod computer;
mod confirm;
pub(super) mod desk;
mod direct;
mod drawing;
mod everyday;
mod fetch;
mod finds;
mod glance;
mod handover;
mod house;
mod ledger;
mod listener;
mod news;
mod no_desktop;
mod once;
mod outbox;
mod pairing;
mod people;
mod pictures;
pub(super) mod provider;
mod push;
mod relay;
mod remote;
mod routes;
mod saves;
mod shown;
mod signed;
mod store;
mod tls;
mod uploads;
mod window;

use super::{
    Session,
    api::{Fault, Input, Result},
    attachments::Files,
    process, store as files,
    turns::Client,
};
pub(super) use ask_here::ask_here;
pub(super) use news::{nudge, tell_approval, tell_reminder, tell_result};
pub(super) use once::undo as undo_saves;
pub(super) use outbox::News;
use pairing::{Pairing, Stage};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, OnceLock},
    time::Duration,
};
pub(super) use store::Pin;
use store::{Book, Phone};
use tokio::sync::watch;

pub(super) const LINK_VERSION: u32 = 1;

/// The key that a connection proved. What it may do is looked up for each request.
#[derive(Clone, Copy)]
struct Peer(Pin);

/// Who stands behind a key right now.
enum Who {
    Phone(Box<Phone>),
    /// Confirmed at the computer, not kept yet: may only run its test.
    Trial(pairing::Candidate),
    Stranger,
}

/// Whether a key may finish a handshake.
#[derive(Clone, Copy, PartialEq)]
enum Admission {
    Yes,
    /// Not on record. A phone that was paired learns from this that it was removed.
    Unknown,
    /// Off, paused or unreadable. Says nothing about the phone, which keeps its pairing.
    NotNow,
}

#[derive(Clone, PartialEq)]
enum Status {
    Off,
    Paused,
    Listening(u16),
    Failed(String),
}

pub(super) struct Hub {
    book: Mutex<std::result::Result<Book, Fault>>,
    identity: OnceLock<tls::Identity>,
    pairing: Mutex<Option<Pairing>>,
    connected: Mutex<BTreeMap<Pin, usize>>,
    status: Mutex<Status>,
    changes: watch::Sender<u64>,
    /// Keeps requests in order while `ledger` decides whether one is new.
    asking: tokio::sync::Mutex<()>,
    /// The last phone that unpaired itself, which still gets its answer.
    leaving: Mutex<Option<Pin>>,
    outbox: Mutex<outbox::Outbox>,
    /// What the assistant asked a phone to do and still waits for.
    calls: Mutex<Vec<calls::Waiting>>,
    relay: Mutex<Option<Arc<away::Relay>>>,
    relay_state: Mutex<relay::State>,
}
impl Default for Hub {
    fn default() -> Self {
        // An unreadable setup code counts as none: phones keep every other path.
        let relay = away::Relay::load().ok().flatten().map(Arc::new);
        let book = Book::load();
        if let Ok(book) = &book {
            calls::note(book);
        }
        Self {
            book: Mutex::new(book),
            identity: OnceLock::new(),
            pairing: Mutex::default(),
            connected: Mutex::default(),
            status: Mutex::new(Status::Off),
            changes: watch::Sender::default(),
            asking: Default::default(),
            leaving: Mutex::default(),
            outbox: Default::default(),
            calls: Mutex::default(),
            relay: Mutex::new(relay),
            relay_state: Mutex::new(relay::State::Off),
        }
    }
}
/// A call to one of the desktop's own routes, made by the phone's code.
fn input(path: &str, body: Value) -> Input {
    Input {
        method: axum::http::Method::POST,
        path: path.into(),
        query: Default::default(),
        body,
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}
impl Hub {
    fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }
    fn changed(&self) {
        self.changes.send_modify(|n| *n += 1);
    }
    fn book(&self) -> Result<Book> {
        lock(&self.book).clone()
    }
    /// Applies one change to the stored record. A failed write changes nothing.
    fn edit<T>(&self, change: impl FnOnce(&mut Book) -> Result<T>) -> Result<T> {
        let mut held = lock(&self.book);
        let mut next = held.clone()?;
        let result = change(&mut next)?;
        next.save()?;
        calls::note(&next);
        *held = Ok(next);
        drop(held);
        self.changed();
        Ok(result)
    }
    fn identity(&self) -> Result<&tls::Identity> {
        if let Some(identity) = self.identity.get() {
            return Ok(identity);
        }
        let made = tls::Identity::open()?;
        Ok(self.identity.get_or_init(|| made))
    }
    /// Asked inside the handshake, and again for open connections after each change.
    fn admission(&self, pin: &Pin) -> Admission {
        match &*lock(&self.book) {
            Ok(book) if !book.enabled || book.paused() => return Admission::NotNow,
            Ok(book) if book.phone(pin).is_some() => return Admission::Yes,
            Err(_) => return Admission::NotNow,
            _ => {}
        }
        if lock(&self.pairing).as_ref().is_some_and(|p| p.admits(pin)) {
            Admission::Yes
        } else {
            Admission::Unknown
        }
    }
    fn who(&self, pin: &Pin) -> Who {
        if let Some(Pairing {
            stage: Stage::Trial(candidate, _),
            ..
        }) = &*lock(&self.pairing)
            && candidate.pin == *pin
        {
            return Who::Trial(candidate.clone());
        }
        if let Ok(book) = &*lock(&self.book)
            && let Some(phone) = book.phone(pin)
        {
            return Who::Phone(Box::new(phone.clone()));
        }
        Who::Stranger
    }
    fn count(&self, pin: Pin, change: isize) {
        let mut connected = lock(&self.connected);
        let now = connected
            .get(&pin)
            .copied()
            .unwrap_or_default()
            .saturating_add_signed(change);
        if now == 0 {
            connected.remove(&pin);
        } else {
            connected.insert(pin, now);
        }
        drop(connected);
        // Remember when a phone was last here. Losing this to a full disk is harmless.
        let stale = lock(&self.book)
            .as_ref()
            .ok()
            .and_then(|b| b.phone(&pin))
            .is_some_and(|p| files::now() - p.seen > 60.);
        if stale {
            let _ = self.edit(|book| {
                if let Some(phone) = book.phones.iter_mut().find(|p| p.pin == pin) {
                    phone.seen = files::now();
                }
                Ok(())
            });
        }
    }
    /// Puts a tested pairing on record.
    fn keep(&self, pin: &Pin, app: &str, write_folders: Vec<String>) -> Result<Phone> {
        let mut held = lock(&self.pairing);
        let Some(pairing) = held.as_mut().filter(|p| !p.expired()) else {
            return Err(Fault::new("pairing_closed", "The pairing ran out of time."));
        };
        let Stage::Trial(candidate, _) = &pairing.stage else {
            return Err(Fault::invalid("Confirm the pairing at the computer first."));
        };
        if candidate.pin != *pin {
            return Err(Fault::invalid("Another phone is being paired."));
        }
        let now = files::now();
        let phone = Phone {
            id: pin.short(),
            name: candidate.name.clone(),
            model: candidate.model.clone(),
            pin: *pin,
            confirm_key: candidate.confirm_key.clone(),
            permissions: candidate.permissions,
            read_folders: vec![],
            write_folders,
            notify: Default::default(),
            offers: BTreeMap::new(),
            added: now,
            seen: now,
            app: app.to_owned(),
            other: BTreeMap::new(),
        };
        self.edit(|book| book.add(phone.clone()))?;
        pairing.stage = Stage::Done(*pin);
        drop(held);
        self.changed();
        Ok(phone)
    }
    fn remove(&self, id: &str) -> Result<String> {
        self.edit(|book| {
            let name = book.by_id(id)?.name.clone();
            book.phones.retain(|p| p.id != id);
            Ok(name)
        })
    }
    /// Whether a phone is paired and phone access is on.
    pub fn paired(&self) -> bool {
        self.book().is_ok_and(|b| b.enabled && !b.phones.is_empty())
    }
    /// Whether a phone may let an action of this risk happen without the computer.
    pub fn may(&self, id: &str, risk: &str) -> bool {
        let Ok(mut book) = self.book() else {
            return false;
        };
        book.by_id(id).is_ok_and(|phone| match risk {
            "read" => true,
            "danger" => phone.permissions.danger,
            _ => phone.permissions.approve,
        })
    }
    /// The self-check's row, or nothing while phone access is off.
    pub fn check(&self) -> Option<(bool, String, String)> {
        let status = lock(&self.status).clone();
        Some(match status {
            Status::Off => return None,
            Status::Paused => (true, "Paused.".into(), String::new()),
            Status::Listening(port) => {
                let phones = self.book().map_or(0, |b| b.phones.len());
                let here = lock(&self.connected).len();
                (
                    true,
                    format!("Port {port} is open. {phones} paired, {here} connected now."),
                    String::new(),
                )
            }
            Status::Failed(why) => (
                false,
                why,
                "In Settings → Phone access, choose another port or switch it off.".into(),
            ),
        })
    }
    /// The self-check's row for the relay, while one is in use.
    pub fn check_relay(&self) -> Option<(bool, String, String)> {
        away::check(self)
    }
    fn set_status(&self, status: Status) {
        let mut held = lock(&self.status);
        if *held != status {
            *held = status;
            drop(held);
            self.changed();
        }
    }
}

/// The files of a phone's question. The computer's own clients have no uploads.
pub(super) async fn attached(
    session: &Session,
    client: &Client,
    question: &Value,
) -> Result<Files> {
    match client {
        Client::Computer => Ok(Files::default()),
        Client::Phone { id, .. } => uploads::attach(session, id, question).await,
    }
}
/// Ends a pairing: its connections, running turns, session grants and records.
fn remove(session: &Session, id: &str) -> Result<()> {
    session.phones.remove(id)?;
    session.turns.stop_all_of(id);
    session.gate.forget(id);
    session.phones.drop_outbox(id);
    // Only ids are left in there, and they expire by themselves.
    let _ = ledger::forget(id);
    uploads::forget(id);
    once::forget(id);
    Ok(())
}
/// The computer's name as the person knows it.
fn computer_name() -> String {
    let pretty = std::fs::read_to_string("/etc/machine-info")
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("PRETTY_HOSTNAME=").map(str::to_owned))
        .map(|v| v.trim_matches('"').to_owned());
    let host = || {
        std::fs::read_to_string("/proc/sys/kernel/hostname")
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    store::clean_name(&pretty.unwrap_or_else(host)).unwrap_or_else(|_| "Computer".into())
}
/// Addresses that a phone may reach: home network and VPN, not containers.
async fn addresses() -> Vec<String> {
    let Ok(text) = process::text("ip", &["-j", "address", "show", "scope", "global", "up"]).await
    else {
        return vec![];
    };
    let listed: Value = serde_json::from_str(&text).unwrap_or_default();
    let mut found: Vec<String> = vec![];
    for link in listed.as_array().into_iter().flatten() {
        let name = link["ifname"].as_str().unwrap_or_default();
        if [
            "docker", "br-", "veth", "virbr", "lo", "podman", "cni", "lxc",
        ]
        .iter()
        .any(|p| name.starts_with(p))
        {
            continue;
        }
        for info in link["addr_info"].as_array().into_iter().flatten() {
            // Privacy addresses change daily and deprecated ones stop working.
            if info["temporary"] == true || info["deprecated"] == true {
                continue;
            }
            if let Some(address) = info["local"].as_str() {
                found.push(address.to_owned());
            }
        }
    }
    found.sort_by_key(|a| a.contains(':'));
    found.truncate(8);
    found
}

/// Keeps the listener in step with the switch until the session ends.
pub(super) async fn run(session: Arc<Session>) {
    tokio::spawn(push::run(session.clone()));
    tokio::spawn(uploads::run());
    tokio::spawn(relay::run(session.clone()));
    let hub = session.phones.clone();
    let mut changes = hub.changes();
    let mut open: Option<(u16, listener::Listener, Option<announce::Announcement>)> = None;
    loop {
        changes.borrow_and_update();
        let mut recheck = None;
        match hub.book() {
            Err(problem) => {
                open = None;
                hub.set_status(Status::Failed(problem.message));
            }
            Ok(book) if !book.enabled => {
                open = None;
                hub.set_status(Status::Off);
            }
            Ok(book) if book.paused() => {
                open = None;
                hub.set_status(Status::Paused);
                if book.paused_until > 0. {
                    let left = (book.paused_until - files::now()).clamp(0.5, 86400.);
                    recheck = Some(Duration::from_secs_f64(left));
                }
            }
            Ok(book)
                if open
                    .as_ref()
                    .is_none_or(|(wanted, ..)| *wanted != book.port) =>
            {
                // Close the old port before opening the new one.
                open = None;
                match listener::start(session.clone(), book.port).await {
                    Ok(listener) => {
                        let port = listener.port;
                        let announced = match hub.identity() {
                            Ok(identity) => announce::start(&identity.pin, port).await.ok(),
                            Err(_) => None,
                        };
                        open = Some((book.port, listener, announced));
                        hub.set_status(Status::Listening(port));
                    }
                    Err(problem) => {
                        hub.set_status(Status::Failed(problem.message));
                        recheck = Some(Duration::from_secs(30));
                    }
                }
            }
            Ok(_) => {}
        }
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return },
            _ = tokio::time::sleep(recheck.unwrap_or(Duration::MAX)), if recheck.is_some() => {}
        }
    }
}
