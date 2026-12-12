//! Desktop routes beyond health and settings. Only the two POSTs can start
//! a desktop application. Recent selections are private to this process.
use super::{Session, bounded, search};
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request},
};
use happy_bot_core::search::{
    Action, ActionType, Candidate, Hit, MAX_HITS, Outcome, Problem, query,
};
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

async fn launch(cmd: Command) -> Outcome<()> {
    let failed = Problem::new(
        "unavailable",
        "The desktop application could not open this result.",
    );
    let mut child = tokio::process::Command::from(cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|_| failed)?;
    // Report immediate launcher errors. An application may stay open indefinitely.
    if let Ok(result) = timeout(Duration::from_millis(180), child.wait()).await {
        if !result.is_ok_and(|status| status.success()) {
            return Err(failed);
        }
    } else {
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
    }
    Ok(())
}

async fn open(s: &Session, request: Open) -> Outcome<Value> {
    let (cmd, hit) = bounded(&OPENS, WAIT, move || {
        files::opener(&request.location, request.id.as_deref())
    })
    .await
    .map_err(|_| BUSY)??;
    launch(cmd).await?;
    if s.settings
        .as_ref()
        .is_ok_and(|cfg| cfg.value.history_days > 0)
        && let Ok(mut recent) = s.recent.lock()
    {
        recent.retain(|item| item.location != hit.location);
        recent.insert(0, hit);
        recent.truncate(6);
    }
    Ok(json!({"ok":true}))
}
async fn activate(s: &Session, request: Activate) -> Outcome<Value> {
    let action = request.action;
    if action.kind == ActionType::Open {
        open(
            s,
            Open {
                location: action.target,
                id: None,
            },
        )
        .await?;
    } else {
        let folders = s
            .settings
            .as_ref()
            .expect("validated snapshot")
            .value
            .folders
            .clone();
        let cmd = bounded(&OPENS, WAIT, move || quick::activate(&action, &folders))
            .await
            .map_err(|_| BUSY)??;
        launch(cmd).await?;
    }
    Ok(json!({"ok":true,"message":"Opened"}))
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
pub(super) async fn route(s: Arc<Session>, req: Request<Body>) -> Outcome<Value> {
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
                    return Err(Problem::invalid("Unknown quick search scope."));
                }
                let lookup = text.clone();
                let results = bounded(&QUICK, WAIT, move || quick::gather(&lookup, &scope))
                    .await
                    .map_err(|_| BUSY)?;
                return Ok(json!({"ok":true,"query":text,"results":results}));
            }
            "/quick/recent" => return Ok(json!({"ok":true,"results":recent(&s).await?})),
            _ => {}
        }
    } else if req.method() == Method::POST && matches!(path, "/open" | "/quick/activate") {
        let is_open = path == "/open";
        let bytes = timeout(WAIT, to_bytes(req.into_body(), 65536))
            .await
            .map_err(|_| INVALID)?
            .map_err(|_| INVALID)?;
        return if is_open {
            open(&s, serde_json::from_slice(&bytes).map_err(|_| INVALID)?).await
        } else {
            activate(&s, serde_json::from_slice(&bytes).map_err(|_| INVALID)?).await
        };
    }
    Err(Problem::new("unknown", "unknown endpoint"))
}
