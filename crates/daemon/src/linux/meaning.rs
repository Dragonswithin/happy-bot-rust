//! Incremental document search is opt-in, independent of filename matching.
//! An unavailable or incomplete document index must not suppress file results.
mod database;
mod potion;
mod source;
pub(super) mod text;
use super::{
    Session,
    api::{self, Fault, Input, Result},
    engine, platform, search, store,
};
use happy_bot_core::{
    loopback,
    schema::{Config, SemanticSearch},
    search::{MAX_HITS, extract, query},
};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Mutex as AsyncMutex, Notify};

#[derive(Default)]
pub(super) struct Index {
    cached: AsyncMutex<Option<Arc<potion::Encoder>>>,
    status: Mutex<Value>,
    control: AsyncMutex<()>,
    pause: AtomicBool,
    cancel: Notify,
}
fn fresh(phase: &str, message: &str) -> Value {
    json!({"phase":phase,"message":message,"current":"","indexed":0,"skipped":0,"problems":[],"total":null,"attempt":1,"started":store::now()})
}
impl Index {
    fn change(&self, f: impl FnOnce(&mut Value)) {
        f(&mut self.status.lock().unwrap_or_else(|e| e.into_inner()))
    }
    fn read(&self) -> Value {
        self.status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    fn busy(&self) -> bool {
        matches!(
            self.read()["phase"].as_str(),
            Some("preparing" | "indexing")
        )
    }
    fn stopped(&self) -> bool {
        self.pause.load(Ordering::Acquire)
    }
    async fn interrupted(&self) {
        loop {
            let notified = self.cancel.notified();
            if self.stopped() {
                return;
            }
            notified.await;
        }
    }
    fn status(&self, c: &Config) -> Value {
        let mut state = self.read();
        if state.is_null() {
            state = fresh("idle", "")
        }
        let age = store::now() - state["started"].as_f64().unwrap_or(0.);
        if let (Some(count), Some(total)) = (state["indexed"].as_u64(), state["total"].as_u64())
            && state["phase"] == "indexing"
            && count > 0
            && age >= 20.
        {
            state["eta_seconds"] =
                ((total.saturating_sub(count) as f64 * age / count as f64) as u64).into()
        }
        let dir = platform::data_root();
        let free = dir
            .ancestors()
            .find_map(|p| nix::sys::statvfs::statvfs(p).ok())
            .map_or(0, |v| v.blocks_available() * v.fragment_size());
        let large = free >= 1024 * 1024 * 1024
            && engine::available() >= 1024. * 1024. * 1024.
            && std::thread::available_parallelism().is_ok_and(|n| n.get() >= 2);
        let mut response = json!({"ok":true,"free_gib":(free as f64/107374182.4).round()/10.,"local_only":c.agent.local_only,"local_context":local_context(c).unwrap_or_default(),"runtime_ready":true,
            "choices":potion::MODELS.iter().map(|m|m.describe()).collect::<Vec<_>>(),
            "recommended":potion::MODELS[usize::from(large)].id});
        if let Some(map) = response.as_object_mut() {
            map.extend(json!(c.semantic_search).as_object().unwrap().clone());
            map.extend(state.as_object().unwrap().clone());
        }
        response
    }
}
fn local_context(c: &Config) -> Option<&str> {
    c.tool_servers.iter().find_map(|(key, entry)| {
        if !entry.enabled || !entry.read_only || !entry.url.is_empty() && !loopback(&entry.url) {
            return None;
        }
        let allowed = entry.tools.as_ref().map_or_else(
            || {
                format!("{} {}", entry.command, entry.args.join(" "))
                    .to_ascii_lowercase()
                    .replace('-', "")
                    .contains("localcontext")
            },
            |t| t.iter().any(|n| n == "machine_context_hybrid_search"),
        );
        allowed.then_some(key.as_str())
    })
}
async fn run(s: Arc<Session>, cfg: SemanticSearch) -> Result<()> {
    let spec = potion::spec(&cfg.model)?;
    tokio::select! {
        _=s.meaning.interrupted()=>return Ok(()),
        r=spec.prepare(&s)=>r?,
    }
    let model = spec.encoder(&s).await?;
    tokio::task::spawn_blocking(move || database::build(s, cfg, model))
        .await
        .map_err(|_| Fault::failed("Indexing stopped unexpectedly."))?
}
fn begin(s: Arc<Session>, cfg: SemanticSearch) {
    s.meaning.pause.store(false, Ordering::Release);
    s.meaning
        .change(|v| *v = fresh("preparing", "Preparing document search"));
    tokio::spawn(async move {
        let result = run(s.clone(), cfg).await;
        s.meaning.change(|state| {
            let (phase, message) = if s.meaning.stopped() {
                ("paused", "Indexing paused. Resume to finish these folders.")
            } else if let Err(e) = &result {
                ("failed", e.message.as_str())
            } else {
                ("ready", "Document index is ready.")
            };
            state["phase"] = phase.into();
            state["message"] = message.into();
            state["current"] = "".into();
        })
    });
}
pub(super) async fn refresh(s: Arc<Session>) {
    let mut delay = 120;
    let mut failures = 0;
    loop {
        tokio::time::sleep(Duration::from_secs(delay)).await;
        let _control = s.meaning.control.lock().await;
        let cfg = &s.settings().value.semantic_search;
        if cfg.folders.is_empty() || s.meaning.stopped() || s.meaning.busy() {
            delay = 120;
            continue;
        }
        begin(s.clone(), cfg.clone());
        drop(_control);
        while s.meaning.busy() {
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
        failures = if s.meaning.read()["phase"] == "failed" {
            failures + 1
        } else {
            0
        };
        delay = if (1..3).contains(&failures) {
            s.meaning.change(|v| v["retry_in_minutes"] = 10.into());
            600
        } else {
            21600
        };
    }
}
async fn setup(s: &Arc<Session>, r: &Input) -> Result {
    let _guard = s.meaning.control.lock().await;
    let settings = s.settings();
    let cfg = &settings.value.semantic_search;
    if r.method == axum::http::Method::GET {
        return Ok(s.meaning.status(&settings.value));
    }
    let action = r.arg("action");
    if action == "pause" {
        s.meaning.pause.store(true, Ordering::Release);
        s.meaning.cancel.notify_one();
        if !s.meaning.busy() {
            s.meaning
                .change(|v| *v = fresh("paused", "Indexing paused."))
        }
    } else if s.meaning.busy() {
        return Err(Fault::new("busy", "Pause the current run first."));
    } else if action == "clear" {
        s.profile().change(|v| {
            v["semantic_search"] = json!(SemanticSearch::default());
            Ok(())
        })?;
        database::remove()?;
        *s.meaning.cached.lock().await = None;
        s.meaning.change(|v| *v = fresh("idle", ""));
    } else if matches!(action, "index" | "restart") {
        let mut next = if action == "restart" {
            cfg.clone()
        } else {
            let mut body = r.body.clone();
            body.as_object_mut().unwrap().remove("action");
            serde_json::from_value::<SemanticSearch>(body)
                .map_err(|_| Fault::invalid("Choose document folders and a supported model."))?
        };
        if next.folders.is_empty()
            || next.folders.len() > 32
            || !(10000..=50_000_000).contains(&next.max_chars)
            || !(0..=100000).contains(&next.max_file_mb)
        {
            return Err(Fault::invalid(
                "Choose up to 32 document folders and valid reading limits.",
            ));
        }
        potion::spec(&next.model)?;
        let mut paths = vec![];
        for raw in &next.folders {
            let root = source::folder(raw)?.to_string_lossy().to_string();
            if !paths.contains(&root) {
                paths.push(root)
            }
        }
        next.folders = paths;
        if action == "restart" {
            database::remove()?
        } else {
            s.profile().change(|v| {
                v["semantic_search"] = json!(next);
                Ok(())
            })?;
        }
        begin(s.clone(), next);
    } else {
        return Err(Fault::invalid("Choose a document indexing action."));
    }
    Ok(s.meaning.status(&s.settings().value))
}

async fn matches(
    s: Arc<Session>,
    text: &str,
    limit: usize,
    group: bool,
) -> Result<(Vec<Value>, bool)> {
    let settings = s.settings();
    let c = &settings.value;
    if c.semantic_search.folders.is_empty() {
        let name = local_context(c)
            .ok_or_else(|| Fault::invalid("Choose document folders in Search settings."))?;
        if search::private(text, c, &s.token, true) {
            return Err(Fault::denied(
                "Remove protected information from the search.",
            ));
        }
        let reply=search::mcp::invoke(&c.tool_servers[name],c.agent.local_only,json!({"name":"machine_context_hybrid_search","arguments":{"query":text,"limit":limit}})).await?;
        let used = reply["structuredContent"]["semantic"]["used"] == true;
        let mut rows = vec![];
        for hit in platform::files::hits(extract(&reply)?, limit) {
            if search::private(&hit.snippet, c, &s.token, false) {
                continue;
            }
            rows.push(if group {
                json!(hit)
            } else {
                json!({"path":hit.location,"title":hit.title,"text":hit.snippet})
            });
        }
        return Ok((rows, used));
    }
    let model = potion::spec(&c.semantic_search.model)?.encoder(&s).await?;
    let vector = model.encode(text);
    let rows = api::blocking(move || database::search(&s, &vector, limit, group)).await?;
    Ok((rows, true))
}
pub(super) async fn tool(s: Arc<Session>, text: &str, limit: usize) -> Result<String> {
    Ok(json!(matches(s, text, limit, false).await?.0).to_string())
}
pub(super) async fn route(s: Arc<Session>, r: &Input) -> Result {
    if r.path == "/search/meaning/setup" {
        return setup(&s, r).await;
    }
    let documents = r.path == "/search/documents";
    let text = query(r.arg(if documents { "q" } else { "query" }));
    let limit = match r.arg("limit") {
        "" => 8,
        n => n
            .parse::<i64>()
            .map_err(|_| Fault::invalid("Limit must be a number."))?
            .clamp(1, MAX_HITS as i64) as usize,
    };
    let c = &s.settings().value;
    if documents
        && (text.chars().count() < 3
            || c.semantic_search.folders.is_empty() && local_context(c).is_none())
    {
        return Ok(json!({"ok":true,"query":text,"available":false,"hits":[]}));
    }
    if text.is_empty() {
        return Err(Fault::invalid("Enter words describing a document."));
    }
    let reason = match matches(s.clone(), &text, limit, true).await {
        Ok((hits, used)) if documents || !hits.is_empty() => {
            return Ok(
                json!({"ok":true,"query":text,"hits":hits,"available":true,"semantic_used":used,"message":if used{"Matches from document embeddings."}else{"LocalContext returned keyword matches."}}),
            );
        }
        Ok(_) => "No matching indexed document was found.".to_string(),
        Err(e) if documents => {
            return Ok(
                json!({"ok":true,"query":text,"available":true,"hits":[],"problem":e.message}),
            );
        }
        Err(e) => e.message,
    };
    let hits = search::files(s, text, limit).await.unwrap_or_default();
    let extra = if hits.is_empty() {
        "Try other words or review the selected folders."
    } else {
        "Showing keyword matches."
    };
    Ok(json!({"ok":true,"semantic_used":false,"hits":hits,"message":format!("{reason} {extra}")}))
}
