//! Chat turns that are running or have just ended, for readers that come and go.
//!
//! The desktop reads a turn from its own request and ends it by hanging up. A phone
//! starts a turn, loses its connection and comes back. `Registry` therefore keeps the
//! events of each turn by number, in memory only: a reader asks for what follows the
//! last event it saw, whoever started the turn. `assistant::Events` records every
//! event here before it goes to the turn's own reader.
//!
//! A finished turn stays for `KEEP` or until `MAX_ENDED` newer ones have ended, and is
//! dropped at once when its conversation is deleted. After that the saved conversation
//! is the record. Background and ephemeral requests are kept out of every list.
//!
//! `changes` wakes everything that shows state to a phone. It carries no data: readers
//! look at the registry again. Locks are never held across an await.
use super::store;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Notify, watch};

const KEEP: Duration = Duration::from_secs(30 * 60);
const MAX_ENDED: usize = 24;
/// Events kept for one turn. Older ones are given up first; see `Next::Gap`.
const MAX_BYTES: usize = 12 * 1024 * 1024;

/// Who a request came from. It is decided by how the request arrived, never by what
/// the request says, and stays with the turn until it ends (docs/PHONE.md).
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(super) enum Client {
    /// The app, the panel, the command line or something started inside the daemon.
    #[default]
    Computer,
    Phone {
        id: String,
        name: String,
    },
}
impl Client {
    /// Separates remembered approvals. Empty for the computer.
    pub fn key(&self) -> &str {
        match self {
            Self::Computer => "",
            Self::Phone { id, .. } => id,
        }
    }
    /// The phone's name, for the action history and for messages.
    pub fn phone(&self) -> Option<&str> {
        match self {
            Self::Computer => None,
            Self::Phone { name, .. } => Some(name),
        }
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct State {
    conversation: String,
    title: String,
    temporary: bool,
    ask_first: bool,
    events: VecDeque<(u64, Arc<Value>)>,
    last: u64,
    bytes: usize,
    outcome: String,
    ended: Option<Instant>,
    stopped_by: Option<Client>,
    /// Its conversation was deleted: keep nothing once it has ended.
    discard: bool,
}

/// What a reader gets for a cursor.
pub(super) enum Next {
    Events(Vec<(u64, Arc<Value>)>),
    /// The wanted events are gone. Continue after this number, and read the
    /// conversation once the turn has ended.
    Gap(u64),
    /// Everything was read and nothing will follow.
    End,
}

pub(super) struct Running {
    pub id: String,
    pub client: Client,
    /// The client's own id for the request, empty from the computer.
    pub request: String,
    listed: bool,
    started: f64,
    state: Mutex<State>,
    /// The newest event's number, and one more change when the turn ends.
    progress: watch::Sender<u64>,
    stop: Notify,
    all: watch::Sender<u64>,
}
impl Running {
    fn new(
        id: String,
        client: Client,
        request: String,
        listed: bool,
        all: watch::Sender<u64>,
    ) -> Arc<Self> {
        Arc::new(Self {
            id,
            client,
            request,
            listed,
            started: store::now(),
            state: Mutex::default(),
            progress: watch::Sender::default(),
            stop: Notify::new(),
            all,
        })
    }
    /// A turn that nobody can look up, for calls that borrow the approval gate.
    pub fn unlisted() -> Arc<Self> {
        Self::new(
            String::new(),
            Client::Computer,
            String::new(),
            false,
            watch::Sender::default(),
        )
    }
    /// The conversation is known: called once the archive has claimed it.
    pub fn begin(&self, conversation: &str, title: &str, temporary: bool) {
        let mut state = lock(&self.state);
        state.conversation = conversation.to_owned();
        state.title = title.to_owned();
        state.temporary = temporary;
        drop(state);
        self.progress.send_modify(|_| ());
        self.changed();
    }
    /// From here on every change of this turn waits for an answer, whatever is allowed
    /// otherwise: the question came from a phone that was locked.
    pub fn ask_first(&self) {
        lock(&self.state).ask_first = true;
    }
    pub fn asks_first(&self) -> bool {
        lock(&self.state).ask_first
    }
    pub fn record(&self, event: &Value) {
        if !self.listed {
            return;
        }
        let size = event.to_string().len();
        let mut state = lock(&self.state);
        state.last += 1;
        let last = state.last;
        state.bytes += size;
        state.events.push_back((last, Arc::new(event.clone())));
        while state.bytes > MAX_BYTES && state.events.len() > 1 {
            if let Some((_, old)) = state.events.pop_front() {
                state.bytes = state.bytes.saturating_sub(old.to_string().len());
            }
        }
        match event["type"].as_str() {
            Some("done") => state.outcome = event["stop"].as_str().unwrap_or("done").to_owned(),
            Some("error") => state.outcome = "error".into(),
            _ => {}
        }
        drop(state);
        self.progress.send_replace(last);
    }
    fn end(&self) {
        let mut state = lock(&self.state);
        if state.ended.is_none() {
            state.ended = Some(Instant::now());
        }
        if state.discard {
            state.events.clear();
            state.title.clear();
        }
        drop(state);
        self.progress.send_modify(|_| ());
        self.changed();
    }
    fn changed(&self) {
        if self.listed {
            self.all.send_modify(|n| *n += 1);
        }
    }
    pub fn after(&self, cursor: u64) -> Next {
        let state = lock(&self.state);
        // A cursor from before a restart may be ahead of this turn.
        let first = state.events.front().map_or(state.last + 1, |(n, _)| *n);
        if cursor + 1 < first && state.last > 0 {
            return Next::Gap(first - 1);
        }
        let new: Vec<_> = state
            .events
            .iter()
            .skip_while(|(n, _)| *n <= cursor)
            .cloned()
            .collect();
        if new.is_empty() && state.ended.is_some() {
            Next::End
        } else {
            Next::Events(new)
        }
    }
    pub fn progress(&self) -> watch::Receiver<u64> {
        self.progress.subscribe()
    }
    /// Ends the turn as Stop does. The turn closes its open calls and saves itself.
    pub fn stop(&self, by: Client) {
        lock(&self.state).stopped_by.get_or_insert(by);
        self.stop.notify_one();
    }
    pub async fn stopping(&self) {
        self.stop.notified().await;
    }
    pub fn stopped_by(&self) -> Option<Client> {
        lock(&self.state).stopped_by.clone()
    }
    pub fn conversation(&self) -> String {
        lock(&self.state).conversation.clone()
    }
    pub fn title(&self) -> String {
        lock(&self.state).title.clone()
    }
    /// Whether its conversation was deleted meanwhile.
    pub fn discarded(&self) -> bool {
        lock(&self.state).discard
    }
    pub fn temporary(&self) -> bool {
        lock(&self.state).temporary
    }
    pub fn ended(&self) -> bool {
        lock(&self.state).ended.is_some()
    }
    /// The row that lists show. Temporary chats belong to the client that has them.
    pub fn summary(&self) -> Value {
        let state = lock(&self.state);
        json!({"id":self.id,"request_id":self.request,"conversation_id":state.conversation,
            "title":state.title,"started":self.started,"running":state.ended.is_none(),
            "outcome":state.outcome,"events":state.last,"temporary":state.temporary,
            "phone":self.client.phone()})
    }
    pub fn visible_to(&self, client: &Client) -> bool {
        self.listed && (self.client == *client || !lock(&self.state).temporary)
    }
}

/// Marks the turn as ended however its task ends.
pub(super) struct Ending(pub Arc<Running>);
impl Drop for Ending {
    fn drop(&mut self) {
        self.0.end();
    }
}

#[derive(Default)]
pub(super) struct Registry {
    turns: Mutex<BTreeMap<String, Arc<Running>>>,
    changes: watch::Sender<u64>,
    conversations: AtomicU64,
}
impl Registry {
    /// Registers a turn before anything about it is checked, so that its id is known
    /// before its first event.
    pub fn open(&self, id: String, client: Client, request: &str, listed: bool) -> Arc<Running> {
        let turn = Running::new(id, client, request.to_owned(), listed, self.changes.clone());
        if listed {
            let mut turns = lock(&self.turns);
            Self::prune(&mut turns);
            turns.insert(turn.id.clone(), turn.clone());
        }
        turn
    }
    fn prune(turns: &mut BTreeMap<String, Arc<Running>>) {
        let mut ended: Vec<(Duration, String)> = turns
            .values()
            .filter_map(|t| {
                let at = lock(&t.state).ended?;
                Some((at.elapsed(), t.id.clone()))
            })
            .collect();
        ended.sort();
        for (n, (age, id)) in ended.iter().enumerate() {
            if n >= MAX_ENDED || *age > KEEP {
                turns.remove(id);
            }
        }
    }
    /// A turn that `client` may see.
    pub fn get(&self, id: &str, client: &Client) -> Option<Arc<Running>> {
        lock(&self.turns)
            .get(id)
            .filter(|t| t.visible_to(client))
            .cloned()
    }
    /// The turns `client` may see, newest first.
    pub fn list(&self, client: &Client) -> Vec<Arc<Running>> {
        let mut turns = lock(&self.turns);
        Self::prune(&mut turns);
        let mut found: Vec<_> = turns
            .values()
            .filter(|t| t.visible_to(client))
            .cloned()
            .collect();
        found.sort_by(|a, b| b.started.total_cmp(&a.started));
        found
    }
    /// Someone at the computer stopped the turn of this conversation.
    pub fn stopped_here(&self, conversation: &str) {
        for turn in lock(&self.turns).values() {
            let mut state = lock(&turn.state);
            if state.ended.is_none() && state.conversation == conversation {
                state.stopped_by.get_or_insert(Client::Computer);
            }
        }
    }
    /// Stops what a removed phone started.
    pub fn stop_all_of(&self, phone: &str) {
        for turn in lock(&self.turns).values() {
            if turn.client.key() == phone && !turn.ended() {
                turn.stop(Client::Computer);
            }
        }
    }
    /// Drops the turns of a deleted conversation, or of all of them. One that still
    /// runs is dropped when it ends.
    pub fn forget(&self, conversation: Option<&str>) {
        lock(&self.turns).retain(|_, t| {
            let mut state = lock(&t.state);
            if conversation.is_some_and(|id| state.conversation != id) {
                return true;
            }
            state.discard = true;
            state.ended.is_none()
        });
    }
    /// The saved conversations are different now.
    pub fn conversations_changed(&self) {
        self.conversations.fetch_add(1, Ordering::Relaxed);
        self.changed();
    }
    pub fn conversations(&self) -> u64 {
        self.conversations.load(Ordering::Relaxed)
    }
    pub fn changed(&self) {
        self.changes.send_modify(|n| *n += 1);
    }
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(id: &str) -> Client {
        Client::Phone {
            id: id.into(),
            name: "Test".into(),
        }
    }
    fn open(registry: &Registry, client: Client, request: &str, listed: bool) -> Arc<Running> {
        registry.open(store::random_id().unwrap(), client, request, listed)
    }
    fn texts(next: Next) -> Vec<String> {
        match next {
            Next::Events(list) => list
                .iter()
                .map(|(n, e)| format!("{n}{}", e["text"].as_str().unwrap_or_default()))
                .collect(),
            Next::Gap(n) => vec![format!("gap {n}")],
            Next::End => vec!["end".into()],
        }
    }

    #[test]
    fn a_reader_continues_where_it_left_off() {
        let registry = Registry::default();
        let turn = open(&registry, phone("a"), "r1", true);
        let ending = Ending(turn.clone());
        assert!(texts(turn.after(0)).is_empty());
        for text in ["A", "B", "C"] {
            turn.record(&json!({"type":"text_delta","text":text}));
        }
        assert_eq!(texts(turn.after(0)), ["1A", "2B", "3C"]);
        assert_eq!(texts(turn.after(2)), ["3C"]);
        assert!(texts(turn.after(3)).is_empty(), "still running");
        turn.record(&json!({"type":"done","stop":"answered"}));
        drop(ending);
        assert_eq!(texts(turn.after(3)), ["4"]);
        assert_eq!(texts(turn.after(4)), ["end"]);
        assert_eq!(turn.summary()["outcome"], "answered");
        assert_eq!(turn.summary()["running"], false);
    }

    #[test]
    fn a_long_turn_gives_up_its_oldest_events_and_says_so() {
        let turn = open(&Registry::default(), phone("a"), "", true);
        let big = "x".repeat(5 * 1024 * 1024);
        for _ in 0..3 {
            turn.record(&json!({"type":"text_delta","text":big}));
        }
        assert_eq!(texts(turn.after(0)), ["gap 1"]);
        assert!(matches!(turn.after(1), Next::Events(e) if e.len() == 2));
    }

    #[test]
    fn lists_keep_temporary_and_hidden_turns_private() {
        let registry = Registry::default();
        open(&registry, phone("a"), "", true).begin("c1", "Shared", false);
        let private = open(&registry, phone("a"), "", true);
        private.begin("c2", "Private", true);
        let hidden = open(&registry, Client::Computer, "", false);
        assert_eq!(registry.list(&phone("a")).len(), 2);
        assert_eq!(registry.list(&phone("b")).len(), 1);
        assert_eq!(registry.list(&Client::Computer).len(), 1);
        assert!(registry.get(&private.id, &phone("b")).is_none());
        assert!(registry.get(&hidden.id, &Client::Computer).is_none());
    }

    #[test]
    fn deleting_a_conversation_drops_its_ended_turns() {
        let registry = Registry::default();
        for (id, ended) in [("c1", true), ("c2", true), ("c1", false)] {
            let turn = open(&registry, Client::Computer, "", true);
            turn.begin(id, "", false);
            if ended {
                turn.end();
            }
        }
        registry.forget(Some("c1"));
        assert_eq!(registry.list(&Client::Computer).len(), 2);
        registry.forget(None);
        let left = registry.list(&Client::Computer);
        assert_eq!(left.len(), 1);
        left[0].record(&json!({"type":"text_delta","text":"late"}));
        left[0].end();
        // Who has not read it learns that something is gone, never what.
        assert_eq!(texts(left[0].after(0)), ["gap 1"]);
        assert_eq!(texts(left[0].after(1)), ["end"]);
        assert!(left[0].discarded());
    }

    #[tokio::test]
    async fn stop_is_kept_for_a_turn_that_is_not_listening_yet() {
        let turn = open(&Registry::default(), phone("a"), "", true);
        turn.stop(phone("a"));
        turn.stop(Client::Computer);
        turn.stopping().await;
        assert_eq!(turn.stopped_by(), Some(phone("a")));
    }
}
