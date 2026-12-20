//! Short-lived jobs that outlast a request. Status and cancellation belong to
//! one generation. A stale worker can never finish a newer job with the same name.
use super::api::{Fault, Result};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

#[derive(Default)]
pub(super) struct Jobs(Mutex<BTreeMap<&'static str, Arc<State>>>);

struct State {
    data: Mutex<Value>,
    cancel: watch::Sender<bool>,
}
pub(super) struct Work(Arc<State>);
/// A non-owning view of a running job for blocking workers. Unlike `Work`,
/// dropping it never ends the job, so it can cross into `spawn_blocking`
/// while the owner keeps responsibility for `finish`.
#[derive(Clone)]
pub(super) struct Probe(Arc<State>);
fn working(s: &State) -> bool {
    s.data.lock().unwrap()["state"] == "working"
}
impl Jobs {
    pub fn any_working(&self) -> bool {
        self.0.lock().unwrap().values().any(|s| working(s))
    }
    pub fn status(&self, name: &str) -> Value {
        self.0.lock().unwrap().get(name).map_or_else(
            || json!({"ok":true,"state":"idle"}),
            |s| s.data.lock().unwrap().clone(),
        )
    }
    pub fn busy(&self, names: &[&str]) -> bool {
        let jobs = self.0.lock().unwrap();
        names
            .iter()
            .any(|n| jobs.get(n).is_some_and(|s| working(s)))
    }
    pub fn start(&self, name: &'static str, conflicts: &[&str], mut data: Value) -> Result<Work> {
        let mut jobs = self.0.lock().unwrap();
        if std::iter::once(name)
            .chain(conflicts.iter().copied())
            .any(|n| jobs.get(n).is_some_and(|s| working(s)))
        {
            return Err(Fault::new(
                "busy",
                "Wait for the current operation to finish and try again.",
            ));
        }
        data["state"] = "working".into();
        data["ok"] = true.into();
        let state = Arc::new(State {
            data: Mutex::new(data),
            cancel: watch::channel(false).0,
        });
        jobs.insert(name, state.clone());
        Ok(Work(state))
    }
    pub fn cancel(&self, name: &str) -> Value {
        if let Some(s) = self.0.lock().unwrap().get(name)
            && working(s)
        {
            s.cancel.send_replace(true);
        }
        self.status(name)
    }
}
fn merge(s: &State, v: Value) {
    let mut state = s.data.lock().unwrap();
    if state["state"] == "working"
        && let (Some(old), Value::Object(new)) = (state.as_object_mut(), v)
    {
        old.extend(new)
    }
}
fn stopped(s: &State) -> Result<()> {
    if *s.cancel.borrow() {
        return Err(Fault::new(
            "stopped",
            "Stopped. You can try again at any time.",
        ));
    }
    Ok(())
}
impl Probe {
    pub fn update(&self, v: Value) {
        merge(&self.0, v)
    }
    pub fn check(&self) -> Result<()> {
        stopped(&self.0)
    }
}
impl Work {
    pub fn probe(&self) -> Probe {
        Probe(self.0.clone())
    }
    pub fn update(&self, v: Value) {
        merge(&self.0, v)
    }
    pub fn progress(&self, message: &str, done: u64, total: u64) -> Result<()> {
        self.check()?;
        self.update(json!({"message":message,"completed":done,"total":total}));
        Ok(())
    }
    pub fn check(&self) -> Result<()> {
        stopped(&self.0)
    }
    pub async fn until_stop<T>(&self, step: impl Future<Output = Result<T>>) -> Result<T> {
        let mut rx = self.0.cancel.subscribe();
        self.check()?;
        tokio::select! {
           biased;
           _=rx.changed()=> Err(Fault::new("stopped","Stopped. You can try again at any time.")),
           result=step=>result,
        }
    }
    pub fn finish(self, result: Result) {
        let mut v = match result {
            Ok(mut v) => {
                v["state"] = "done".into();
                v
            }
            Err(e) => json!({"state":"failed","code":e.code,"message":e.message,"error":e.message}),
        };
        v["completed"] = 0.into();
        v["total"] = 0.into();
        self.update(v);
    }
}
impl Drop for Work {
    fn drop(&mut self) {
        self.update(
            json!({"state":"failed","message":"The operation ended unexpectedly. Try again."}),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn start_once_stop_and_retry() {
        let jobs = Jobs::default();
        let first = jobs.start("one", &[], json!({})).unwrap();
        assert!(jobs.busy(&["one"]));
        assert!(jobs.start("two", &["one"], json!({})).is_err());
        jobs.cancel("one");
        let result = first_result(&first).await;
        first.finish(result);
        assert_eq!(jobs.status("one")["code"], "stopped");
        let retry = jobs.start("one", &[], json!({})).unwrap();
        retry.finish(Ok(json!({"ok":true})));
        assert_eq!(jobs.status("one")["state"], "done");
    }
    async fn first_result(w: &Work) -> Result {
        w.until_stop(std::future::pending()).await
    }
}
