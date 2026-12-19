//! Single-use approval handles, revocation on cancellation, and an action journal.
//! The approval card's detail is the call's arguments, preceded by the reason a
//! per-call assessment gave (`tools::gate`), such as a complete rename preview.
use super::{
    api::{self, Fault, Input, Result},
    assistant::Turn,
    platform, store,
};
use happy_bot_core::schema::Approval;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::oneshot;
#[derive(Default)]
pub(super) struct Gate {
    waiting: Mutex<BTreeMap<String, oneshot::Sender<(bool, bool)>>>,
    grants: Mutex<BTreeSet<String>>,
}
struct Handle(Arc<Gate>, String);
impl Drop for Handle {
    fn drop(&mut self) {
        if let Ok(mut wait) = self.0.waiting.lock() {
            wait.remove(&self.1);
        }
    }
}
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
        self.waiting
            .lock()
            .map_err(|_| expired())?
            .remove(r.arg("id"))
            .ok_or_else(expired)?
            .send((allow, r.flag("remember")))
            .map_err(|_| expired())?;
        Ok(api::ok())
    }
    fn granted(&self, tool: &str) -> bool {
        self.grants.lock().is_ok_and(|set| set.contains(tool))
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
    let row = json!({"time":chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%z").to_string(),"tool":call["name"],"risk":risk,"outcome":outcome,"arguments":call["arguments"].to_string().chars().take(2000).collect::<String>()});
    data.extend_from_slice(row.to_string().as_bytes());
    data.push(b'\n');
    store::replace(&path, &data)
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
    let ask = needs_approval(&config.approval_policy, risk);
    if !force && (!ask || config.skynet_mode || !danger && gate.granted(tool)) {
        return audit(call, risk, "ran without asking");
    }
    let id = store::random_id()?;
    let (tx, rx) = oneshot::channel();
    gate.waiting
        .lock()
        .map_err(|_| expired())?
        .insert(id.clone(), tx);
    let _handle = Handle(gate.clone(), id.clone());
    let rememberable = !danger && !force;
    let mut detail = serde_json::to_string_pretty(&call["arguments"]).unwrap_or_default();
    if let Some(reason) = reason.filter(|r| !r.is_empty()) {
        detail = format!("{reason}\n\n{detail}");
    }
    turn.emit(json!({"type":"approval_required","id":id,"call_id":call["id"],"tool":tool,"risk":risk,"summary":summary,"detail":detail,"can_remember":rememberable})).await?;
    let (decision, remember) = match tokio::time::timeout(Duration::from_secs(300), rx).await {
        Ok(Ok((true, remember))) => ("allow", remember),
        Ok(Ok((false, _))) => ("deny", false),
        _ => ("timeout", false),
    };
    turn.emit(json!({"type":"approval_resolved","id":id,"decision":decision}))
        .await?;
    audit(call, risk, decision)?;
    if decision != "allow" {
        return Err(Fault::denied(if decision == "deny" {
            "The user declined this action. Do not retry it."
        } else {
            "The approval request expired."
        }));
    }
    if remember && rememberable {
        gate.grants
            .lock()
            .map_err(|_| expired())?
            .insert(tool.to_owned());
    }
    Ok(())
}
