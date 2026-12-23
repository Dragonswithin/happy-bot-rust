//! Desktop routes beyond health and settings. Only the two POSTs can start
//! a desktop application. Recent selections are private to this process.
use super::{Session, bounded, browsers, platform, search, store, web};
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request},
};
use happy_bot_core::search::{
    Action, ActionType, Candidate, Hit, MAX_HITS, Outcome, Problem, query,
};
use happy_bot_platform::process::detach;
use happy_bot_platform::{files, quick};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    process::{Command, Stdio},
    sync::Arc,
    time::Duration,
};
use tokio::{sync::Semaphore, time::timeout};

static QUICK: Semaphore = Semaphore::const_new(3);
static OPENS: Semaphore = Semaphore::const_new(2);
const WAIT: Duration = Duration::from_secs(2);
const BUSY: Problem = Problem::new("busy", "Desktop access is busy. Try again.");
const INVALID: Problem = Problem::invalid("Supply a valid file location or a typed shortcut.");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    location: String,
    id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Activate {
    action: Action,
}

const UNOPENED: Problem = Problem::new(
    "unavailable",
    "The desktop application could not open this result.",
);
/// Hand something to the Windows shell. Windows may ask the user which program
/// to use, so an answer that takes longer is not a failure.
#[cfg(windows)]
pub(super) async fn launch(item: files::Launch) -> Outcome<()> {
    let job = tokio::task::spawn_blocking(move || item.start());
    match timeout(WAIT, job).await {
        Ok(Ok(Ok(()))) | Err(_) => Ok(()),
        _ => Err(UNOPENED),
    }
}
#[cfg(target_os = "linux")]
pub(super) use start as launch;
/// Start a program that outlives this one.
pub(super) async fn start(mut cmd: Command) -> Outcome<()> {
    #[cfg(target_os = "linux")]
    if let Ok(token) = super::runner::ACTIVATION.try_with(String::clone)
        && !token.is_empty()
    {
        cmd.env("XDG_ACTIVATION_TOKEN", token);
    }
    detach(&mut cmd);
    let mut child = tokio::process::Command::from(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| UNOPENED)?;
    // Report immediate launcher errors. An application may stay open indefinitely.
    if let Ok(result) = timeout(Duration::from_millis(180), child.wait()).await {
        if !result.is_ok_and(|status| status.success()) {
            return Err(UNOPENED);
        }
    } else {
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
    }
    Ok(())
}

pub(super) async fn open_hit(s: &Session, hit: Hit) -> Outcome<Value> {
    open(
        s,
        Open {
            id: Some(hit.id),
            location: hit.location,
        },
    )
    .await
}
pub(super) async fn quick_action(s: &Session, action: Action) -> super::api::Result {
    activate(s, Activate { action }).await
}
async fn open(s: &Session, request: Open) -> Outcome<Value> {
    let (cmd, hit) = bounded(&OPENS, WAIT, move || {
        files::opener(&request.location, request.id.as_deref())
    })
    .await
    .map_err(|_| BUSY)??;
    launch(cmd).await?;
    if s.settings().value.history_days > 0
        && let Ok(mut recent) = s.recent.lock()
    {
        recent.retain(|item| item.location != hit.location);
        recent.insert(0, hit);
        recent.truncate(6);
    }
    Ok(json!({"ok":true}))
}
async fn activate(s: &Session, request: Activate) -> super::api::Result {
    let action = request.action;
    if action.target.is_empty() || action.target.len() > 8192 || action.target.contains('\0') {
        return Err(INVALID.into());
    }
    if action.kind == ActionType::Command
        && let Some(result) = super::controls::activate(s, &action.target).await
    {
        return result;
    }
    if matches!(action.kind, ActionType::Copy | ActionType::Character) {
        use tokio::io::AsyncWriteExt;
        let failed = Problem::failed("Could not copy that to the clipboard.");
        if let Some(binary) = files::program("wl-copy") {
            let mut child = tokio::process::Command::new(binary)
                .args(["--type", "text/plain;charset=utf-8"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|_| failed)?;
            timeout(WAIT, async {
                let mut input = child.stdin.take().ok_or(failed)?;
                input
                    .write_all(action.target.as_bytes())
                    .await
                    .map_err(|_| failed)?;
                drop(input);
                child
                    .wait()
                    .await
                    .map_err(|_| failed)?
                    .success()
                    .then_some(())
                    .ok_or(failed)
            })
            .await
            .map_err(|_| failed)??;
        } else {
            super::process::text(
                "qdbus6",
                &[
                    "org.kde.klipper",
                    "/klipper",
                    "org.kde.klipper.klipper.setClipboardContents",
                    &action.target,
                ],
            )
            .await
            .map_err(|_| failed)?;
        }
        return Ok(json!({"ok":true,"message":"Copied"}));
    } else if matches!(action.kind, ActionType::Bookmark | ActionType::Visited) {
        launch(files::web_opener(&action.target)?).await?;
    } else if action.kind == ActionType::Reveal {
        let (_, hit) = bounded(&OPENS, WAIT, move || files::opener(&action.target, None))
            .await
            .map_err(|_| BUSY)??;
        reveal(&hit)
            .await
            .map_err(|_| Problem::failed("Could not show that item in the file manager."))?;
    } else if action.kind == ActionType::Open {
        open(
            s,
            Open {
                location: action.target,
                id: None,
            },
        )
        .await?;
    } else {
        let folders = s.settings().value.folders.clone();
        let cmd = bounded(&OPENS, WAIT, move || quick::activate(&action, &folders))
            .await
            .map_err(|_| BUSY)??;
        launch(cmd).await?;
    }
    Ok(json!({"ok":true,"message":"Opened"}))
}
/// Show a checked file or folder selected in the file manager.
#[cfg(windows)]
async fn reveal(hit: &Hit) -> Outcome<()> {
    launch(files::revealer(&hit.location)).await
}
#[cfg(target_os = "linux")]
async fn reveal(hit: &Hit) -> Outcome<()> {
    let uri = url::Url::from_file_path(&hit.location).map_err(|_| INVALID)?;
    let list = serde_json::to_string(&[uri.as_str()]).map_err(|_| INVALID)?;
    super::process::text(
        "gdbus",
        &[
            "call",
            "--session",
            "--dest",
            "org.freedesktop.FileManager1",
            "--object-path",
            "/org/freedesktop/FileManager1",
            "--method",
            "org.freedesktop.FileManager1.ShowItems",
            &list,
            "",
        ],
    )
    .await
    .map_err(|_| UNOPENED)?;
    Ok(())
}
async fn recent(s: &Session) -> Outcome<Vec<Hit>> {
    let saved = s.recent.lock().map_err(|_| BUSY)?.clone();
    bounded(&QUICK, WAIT, move || {
        let paths = saved
            .iter()
            .map(|h| Candidate::from(std::path::PathBuf::from(&h.location)))
            .collect();
        let mut hits = files::hits(paths, 6);
        hits.retain(|hit| saved.iter().any(|v| v.id == hit.id));
        hits
    })
    .await
    .map_err(|_| BUSY)
}
pub(super) async fn route(s: Arc<Session>, req: Request<Body>) -> super::api::Result {
    let path = req.uri().path();
    if req.method() == Method::GET {
        let params = url::form_urlencoded::parse(req.uri().query().unwrap_or("").as_bytes());
        let mut text = String::new();
        let mut limit = 8;
        let mut scope = "all".to_owned();
        for (key, value) in params {
            match key.as_ref() {
                "q" => text = query(&value),
                "limit" if path == "/search" => {
                    limit = value
                        .parse::<i64>()
                        .map_err(|_| Problem::invalid("limit must be a number"))?
                        .clamp(1, MAX_HITS as i64) as usize
                }
                "scope" => scope = value.into_owned(),
                _ => {}
            }
        }
        match path {
            "/search" => {
                let hits = search::files(s, text.clone(), limit).await?;
                return Ok(json!({"ok":true,"query":text,"hits":hits}));
            }
            "/quick" => {
                if !matches!(
                    scope.as_str(),
                    "all" | "start" | "commands" | "files" | "calculate"
                ) {
                    return Err(Problem::invalid("Unknown quick search scope.").into());
                }
                let results = quick_results(s, text.clone(), scope).await?;
                return Ok(json!({"ok":true,"query":text,"results":results}));
            }
            "/quick/recent" => {
                return Ok(json!({"ok":true,"results":recent_items(&s).await?}));
            }
            _ => {}
        }
    } else if req.method() == Method::POST && matches!(path, "/open" | "/quick/activate") {
        let is_open = path == "/open";
        let bytes = timeout(WAIT, to_bytes(req.into_body(), 65536))
            .await
            .map_err(|_| INVALID)?
            .map_err(|_| INVALID)?;
        return if is_open {
            open(&s, serde_json::from_slice(&bytes).map_err(|_| INVALID)?)
                .await
                .map_err(Into::into)
        } else {
            activate(&s, serde_json::from_slice(&bytes).map_err(|_| INVALID)?).await
        };
    }
    Err(Problem::new("unknown", "unknown endpoint").into())
}

/// What was used last: applications, documents, settings pages, sites and chats.
pub(super) async fn recent_items(s: &Arc<Session>) -> Outcome<Vec<Value>> {
    let (selected, s) = (recent(s).await?, s.clone());
    bounded(&QUICK, WAIT, move || suggestions(&s, selected))
        .await
        .map_err(|_| BUSY)
}
fn chats(s: &Session, text: &str, since: f64) -> Vec<Value> {
    if s.settings().value.history_days <= 0 {
        return vec![];
    }
    let mut items = s.archive.suggestions().unwrap_or_default();
    if text.is_empty() {
        items.sort_by(|a, b| {
            b["updated"]
                .as_f64()
                .partial_cmp(&a["updated"].as_f64())
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    }
    let lower = text.to_lowercase();
    let words: Vec<_> = lower.split_whitespace().collect();
    items
        .iter()
        .filter_map(|item| chat_result(item, since, &words))
        .take(3)
        .collect()
}

fn chat_result(summary: &Value, since: f64, words: &[&str]) -> Option<Value> {
    if summary["updated"].as_f64()? <= since {
        return None;
    }
    let id = summary["id"].as_str()?;
    let title = summary["title"].as_str()?;
    let lower = title.to_lowercase();
    if !words.iter().all(|word| lower.contains(word)) {
        return None;
    }
    Some(json!({
        "kind": "quick",
        "title": title,
        "subtitle": "Earlier conversation",
        "icon": "view-history",
        "action": {"type": "conversation", "target": id},
    }))
}

pub(super) async fn quick_results(
    s: Arc<Session>,
    text: String,
    scope: String,
) -> Outcome<Vec<Value>> {
    if matches!(scope.as_str(), "all" | "start" | "calculate")
        && let Some(item) = super::answers::row(&text).await
    {
        return Ok(vec![item]);
    }
    bounded(&QUICK, WAIT, move || gather(&s, &text, &scope))
        .await
        .map_err(|_| BUSY)
}
fn gather(s: &Session, text: &str, scope: &str) -> Vec<Value> {
    let mut out = if matches!(scope, "all" | "calculate" | "start") {
        super::characters::find(text)
    } else {
        vec![]
    };
    if matches!(scope, "all" | "start" | "commands")
        && let Some(hit) = super::controls::row(text)
    {
        out.insert(0, hit)
    }
    out.extend(quick::gather(text, scope).iter().map(|v| json!(v)));
    if matches!(scope, "all" | "files") && text.chars().count() >= 2 {
        let since = web::revision();
        let hits = browsers::find(s, text, since);
        if since == web::revision() {
            out.extend(hits)
        }
        out.extend(chats(s, text, 0.));
    }
    out.truncate(20);
    out
}
fn suggestions(s: &Session, selected: Vec<Hit>) -> Vec<Value> {
    let cfg = &s.settings().value;
    if cfg.history_days <= 0 {
        return Vec::new();
    }
    let since = web::revision();
    let cutoff = since.max(store::now() - cfg.history_days as f64 * 86400.);
    let removed = web::removed();
    let mut apps = Vec::new();
    let mut docs: Vec<_> = selected.iter().map(|v| json!(v)).collect();
    let mut settings = Vec::new();
    let mut sites = Vec::new();
    let data = platform::data_root();
    let db = data
        .parent()
        .unwrap_or(&data)
        .join("kactivitymanagerd/resources/database");
    if db.is_file() {
        let all = quick::registered();
        let runtime = platform::runtime_root();
        browsers::snapshot(&db, |conn| {
            let mut stmt=conn.prepare("SELECT c.targettedResource,COALESCE(i.title,''),max(c.lastUpdate) as used FROM ResourceScoreCache c LEFT JOIN ResourceInfo i ON i.targettedResource=c.targettedResource GROUP BY c.targettedResource ORDER BY used DESC LIMIT 250")?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let target: String = r.get(0)?;
                let title: String = r.get(1)?;
                let used: f64 = r.get(2)?;
                let file = target.strip_prefix("file://").unwrap_or(&target);
                if used <= cutoff || used <= removed[file].as_f64().unwrap_or_default() {
                    continue;
                }
                if let Some(id) = target.strip_prefix("applications:") {
                    if apps.len() < 6
                        && !id.contains("io.github.dragonswithin.happybot")
                        && let Some(row) = all.iter().find(|q| {
                            q.action.kind == ActionType::Launch
                                && q.action.target.ends_with(&format!("/{id}"))
                        })
                    {
                        apps.push(json!(row))
                    }
                } else if let Some(id) = target.strip_prefix("kcm:") {
                    if settings.len() < 3
                        && let Some(row) = all.iter().find(|q| {
                            q.action.kind == ActionType::Settings && q.action.target == id
                        })
                    {
                        settings.push(json!(row))
                    }
                } else if file.starts_with('/') && docs.len() < 6 {
                    let path = std::path::Path::new(file);
                    if ["/tmp", "/run", "/proc", "/dev"]
                        .iter()
                        .any(|d| path.starts_with(d))
                        || runtime.parent().is_some_and(|p| {
                            p != std::path::Path::new("/tmp") && path.starts_with(p)
                        })
                        || docs.iter().any(|v| v["location"] == file)
                    {
                        continue;
                    }
                    if let Some(hit) = files::hits(vec![Candidate::from(path.to_owned())], 1).pop()
                    {
                        docs.push(json!(hit))
                    }
                } else if sites.len() < 4
                    && cfg.ui.search_history
                    && let Some((host, _)) = happy_bot_core::site_identity(&target)
                {
                    sites.push(json!({"kind":"quick","title":if title.is_empty(){&host}else{&title},"icon":"internet-web-browser","subtitle":format!("Visited · {host}"),"site_host":host,"action":{"type":"visited","target":target}}))
                }
            }
            Ok(())
        });
    }
    #[cfg(windows)]
    for (path, used) in platform::recent::documents() {
        if docs.len() >= 6 {
            break;
        }
        let location = path.to_string_lossy();
        if used <= cutoff
            || used <= removed[&*location].as_f64().unwrap_or_default()
            || path.starts_with(std::env::temp_dir())
            || docs.iter().any(|v| v["location"] == *location)
        {
            continue;
        }
        if let Some(hit) = files::hits(vec![Candidate::from(path)], 1).pop() {
            docs.push(json!(hit));
        }
    }
    apps.extend(docs);
    apps.extend(settings);
    if s.settings().value.ui.search_history {
        apps.extend(sites)
    }
    apps.extend(chats(s, "", since));
    if since != web::revision() || s.settings().value.history_days <= 0 {
        return vec![];
    }
    apps
}
