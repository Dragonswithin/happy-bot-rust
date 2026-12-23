//! Single-use approval handles, revocation on cancellation, and an action journal.
//! A turn keeps the rights of the client that started it (`turns::Client`): Skynet
//! mode and grants remembered on the computer do not reach a phone's turn, and a
//! phone that may not approve something leaves the answer to the computer. The
//! journal names the phone that asked and the phone that answered. A run of like
//! changes can stay one row of it (`audit_step`). A Happy Bot without a desktop
//! (`always_on`) has nobody at the computer: what the asking phone may not approve
//! is declined at once (`nobody_to_ask`).
//! The approval card's detail is the call's arguments, preceded by the reason a
//! per-call assessment gave (`tools::gate`), such as a complete rename preview.
use super::{
    api::{self, Fault, Input, Result},
    assistant::Turn,
    platform, store,
    turns::{Client, Running},
};
use happy_bot_core::schema::Approval;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::oneshot;
struct Answer {
    allow: bool,
    remember: bool,
    by: Client,
}
struct Waiting {
    answer: oneshot::Sender<Answer>,
    /// The `approval_required` event as every client got it.
    event: Value,
    turn: Arc<Running>,
}
#[derive(Default)]
pub(super) struct Gate {
    waiting: Mutex<BTreeMap<String, Waiting>>,
    /// Tools allowed for the session, each for one client only (`Client::key`).
    grants: Mutex<BTreeSet<(String, String)>>,
}
struct Handle(Arc<Gate>, String, Arc<super::Session>);
impl Drop for Handle {
    fn drop(&mut self) {
        if let Ok(mut wait) = self.0.waiting.lock() {
            wait.remove(&self.1);
        }
        self.2.phones.withdraw("approval", Some(&self.1));
        self.2.turns.changed();
    }
}
/// How long an approval waits for an answer.
const WAIT: Duration = Duration::from_secs(300);
fn expired() -> Fault {
    Fault::missing("That request is no longer waiting for an answer.")
}
impl Gate {
    pub fn resolve(&self, r: &Input) -> Result {
        let allow = match r.arg("decision") {
            "allow" => true,
            "deny" => false,
            _ => return Err(Fault::invalid("Choose allow or deny.")),
        };
        self.answer(r.arg("id"), allow, r.flag("remember"), Client::Computer)?;
        Ok(api::ok())
    }
    /// Answers a waiting approval once. The caller has checked that `by` may.
    pub fn answer(&self, id: &str, allow: bool, remember: bool, by: Client) -> Result<()> {
        self.waiting
            .lock()
            .map_err(|_| expired())?
            .remove(id)
            .ok_or_else(expired)?
            .answer
            .send(Answer {
                allow,
                remember,
                by,
            })
            .map_err(|_| expired())
    }
    /// A waiting approval's event and turn, for a client that wants to answer it.
    pub fn find(&self, id: &str, client: &Client) -> Result<(Value, Arc<Running>)> {
        self.waiting
            .lock()
            .map_err(|_| expired())?
            .get(id)
            .filter(|w| w.turn.visible_to(client))
            .map(|w| (w.event.clone(), w.turn.clone()))
            .ok_or_else(expired)
    }
    /// Every approval `client` may see, oldest first.
    pub fn open(&self, client: &Client) -> Vec<(Value, Arc<Running>)> {
        let Ok(waiting) = self.waiting.lock() else {
            return vec![];
        };
        let mut found: Vec<_> = waiting
            .values()
            .filter(|w| w.turn.visible_to(client))
            .map(|w| (w.event.clone(), w.turn.clone()))
            .collect();
        found.sort_by(|a, b| {
            a.0["asked"]
                .as_f64()
                .partial_cmp(&b.0["asked"].as_f64())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        found
    }
    /// Forgets what a removed phone was allowed for the session.
    pub fn forget(&self, client: &str) {
        if let Ok(mut grants) = self.grants.lock() {
            grants.retain(|(key, _)| key != client);
        }
    }
    fn granted(&self, client: &Client, tool: &str) -> bool {
        self.grants
            .lock()
            .is_ok_and(|set| set.contains(&(client.key().to_owned(), tool.to_owned())))
    }
}
/// Whether `client` may let an action of this risk happen. The computer always may.
fn may(session: &super::Session, client: &Client, risk: &str) -> bool {
    match client {
        Client::Computer => true,
        Client::Phone { id, .. } => session.phones.may(id, risk),
    }
}
static AUDIT: Mutex<()> = Mutex::new(());
pub(super) fn activity() -> Result<Vec<Value>> {
    let path = platform::runtime_root().join("actions.jsonl");
    let data = store::bytes(&path, 2 * 1024 * 1024)
        .map_err(|_| store::storage())?
        .unwrap_or_default();
    Ok(data
        .split(|b| *b == b'\n')
        .filter_map(|row| serde_json::from_slice(row).ok())
        .collect())
}
pub(super) fn clear() -> Result {
    let _guard = AUDIT.lock().map_err(|_| store::storage())?;
    let path = platform::runtime_root().join("actions.jsonl");
    super::undo::clear()?;
    if path.exists() {
        std::fs::remove_file(path).map_err(|_| store::storage())?;
    }
    Ok(api::ok())
}
pub(super) fn audit(call: &Value, risk: &str, outcome: &str) -> Result<()> {
    audit_for(call, risk, outcome, &Client::Computer, None)
}
/// `audit` for a turn of `client`, with the client that answered its approval.
pub(super) fn audit_for(
    call: &Value,
    risk: &str,
    outcome: &str,
    client: &Client,
    answered: Option<&Client>,
) -> Result<()> {
    audit_step(risk, outcome, client, answered, |_| (call.clone(), false))
}
/// `audit_for` for a change that may be one more step of the newest row, such as the
/// next picture of a run. `step` sees that row, or nothing in an empty journal, and
/// answers with the call to write and with whether it takes the row's place.
pub(super) fn audit_step(
    risk: &str,
    outcome: &str,
    client: &Client,
    answered: Option<&Client>,
    step: impl FnOnce(Option<&Value>) -> (Value, bool),
) -> Result<()> {
    if risk == "read" {
        return Ok(());
    }
    let _guard = AUDIT.lock().map_err(|_| store::storage())?;
    let path = platform::runtime_root().join("actions.jsonl");
    let mut data = store::bytes(&path, 2 * 1024 * 1024)
        .map_err(|_| store::storage())?
        .unwrap_or_default();
    if data.len() > 1_000_000 {
        let halfway = data.len() / 2;
        let drop = data[halfway..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(data.len(), |n| halfway + n + 1);
        data.drain(..drop);
    }
    let end = data.len() - usize::from(data.ends_with(b"\n"));
    let start = data[..end]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |n| n + 1);
    let newest: Option<Value> = serde_json::from_slice(&data[start..end]).ok();
    let (call, replaces) = step(newest.as_ref());
    if replaces && newest.is_some() {
        data.truncate(start);
    }
    let call = &call;
    let mut row = json!({"time":chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%z").to_string(),"tool":call["name"],"risk":risk,"outcome":outcome,"arguments":call["arguments"].to_string().chars().take(2000).collect::<String>()});
    if let Some(name) = client.phone() {
        row["phone"] = name.into();
    }
    if let Some(name) = answered.and_then(Client::phone) {
        row["answered_on"] = name.into();
    }
    data.extend_from_slice(row.to_string().as_bytes());
    data.push(b'\n');
    store::replace(&path, &data)
}
/// Whether the client that asked can answer a prompt of this risk itself. A phone
/// needs the right to approve changes for every answer, also for one about reading.
fn can_answer(session: &super::Session, client: &Client, risk: &str) -> bool {
    may(
        session,
        client,
        if risk == "read" { "change" } else { risk },
    )
}
/// Why an action is declined that the asking phone may not approve, on a computer
/// where nobody can be asked. `tools::dispatch` repeats the sentence to the person.
fn nobody_to_ask(client: &Client) -> Fault {
    Fault::new(
        "nobody_to_ask",
        format!(
            "{} may not approve this, and nobody can be asked at the computer, because this Happy Bot runs without a desktop.",
            client.phone().unwrap_or("This phone")
        ),
    )
}
pub(super) fn needs_approval(policy: &Approval, risk: &str) -> bool {
    risk == "danger"
        || *policy == Approval::Everything
        || (risk == "change" && *policy == Approval::Changes)
}
pub(super) async fn check(
    turn: &mut Turn,
    call: &Value,
    risk: &str,
    summary: &str,
    force: bool,
) -> Result<()> {
    check_with(turn, call, risk, summary, None, force).await
}
/// `check` with the assessed reason shown above the arguments.
pub(super) async fn check_with(
    turn: &mut Turn,
    call: &Value,
    risk: &str,
    summary: &str,
    reason: Option<&str>,
    force: bool,
) -> Result<()> {
    let config = &turn.session.settings().value;
    let tool = call["name"]
        .as_str()
        .ok_or_else(|| Fault::invalid("Missing tool."))?;
    let gate = turn.session.gate.clone();
    let danger = risk == "danger";
    let client = turn.running().client.clone();
    let force = force || risk != "read" && turn.running().asks_first();
    let allowed = may(&turn.session, &client, risk);
    let ask = needs_approval(&config.approval_policy, risk) || risk != "read" && !allowed;
    let trusted = allowed
        && (config.skynet_mode && client == Client::Computer
            || !danger && gate.granted(&client, tool));
    if !force && (!ask || trusted) {
        return audit_for(call, risk, "ran without asking", &client, None);
    }
    if super::always_on::on() && !can_answer(&turn.session, &client, risk) {
        audit_for(
            call,
            risk,
            "declined, nobody at the computer",
            &client,
            None,
        )?;
        return Err(nobody_to_ask(&client));
    }
    let id = store::random_id()?;
    let (tx, rx) = oneshot::channel();
    let rememberable = !danger && !force && allowed;
    let mut detail = serde_json::to_string_pretty(&call["arguments"]).unwrap_or_default();
    if let Some(reason) = reason.filter(|r| !r.is_empty()) {
        detail = format!("{reason}\n\n{detail}");
    }
    let now = store::now();
    let mut event = json!({"type":"approval_required","id":id,"call_id":call["id"],"tool":tool,"risk":risk,"summary":summary,"detail":detail,"can_remember":rememberable,"asked":now,"expires":now + WAIT.as_secs_f64()});
    if danger {
        // A phone signs this together with the text it showed (docs/PHONE.md).
        event["challenge"] = store::random_id()?.into();
    }
    gate.waiting.lock().map_err(|_| expired())?.insert(
        id.clone(),
        Waiting {
            answer: tx,
            event: event.clone(),
            turn: turn.running().clone(),
        },
    );
    let _handle = Handle(gate.clone(), id.clone(), turn.session.clone());
    turn.session.turns.changed();
    let _asking = super::phone::ask_here(&turn.session, &event, &client, allowed);
    super::phone::tell_approval(&turn.session, &event, turn.running());
    turn.emit(event).await?;
    let (decision, remember, by) = match tokio::time::timeout(WAIT, rx).await {
        Ok(Ok(a)) if a.allow => ("allow", a.remember, Some(a.by)),
        Ok(Ok(a)) => ("deny", false, Some(a.by)),
        _ => ("timeout", false, None),
    };
    let mut resolved = json!({"type":"approval_resolved","id":id,"decision":decision});
    if let Some(name) = by.as_ref().and_then(Client::phone) {
        resolved["by"] = name.into();
    }
    turn.emit(resolved).await?;
    audit_for(call, risk, decision, &client, by.as_ref())?;
    if decision != "allow" {
        return Err(Fault::denied(if decision == "deny" {
            "The user declined this action. Do not retry it."
        } else {
            "The approval request expired."
        }));
    }
    if remember && rememberable && by.as_ref() == Some(&client) {
        gate.grants
            .lock()
            .map_err(|_| expired())?
            .insert((client.key().to_owned(), tool.to_owned()));
    }
    Ok(())
}
