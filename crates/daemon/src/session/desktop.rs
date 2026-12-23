//! Showing the app and its place on the desktop.
//!
//! `Windows` counts the requests to show a view, and the running app waits for
//! the next one. What depends on the desktop is in `linux` and `windows`, which
//! offer the same functions: whether the app runs, starting at login, the search
//! field and its shortcut.
//! `POST /app/show` with `fix` notes the selection (`selection::capture`)
//! before the app is woken, because the app may take the focus.
use super::{
    Session, actions,
    api::{self, Fault, Input, Result},
};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
use linux as native;
#[cfg(target_os = "linux")]
pub(super) use linux::plasma;
pub(super) use native::repair_login;
use native::{login, running};
use serde_json::{Value, json};
use std::{
    env::consts::EXE_SUFFIX,
    process::Command,
    time::{Duration, Instant},
};
use tokio::sync::watch;
#[cfg(windows)]
use windows as native;

#[derive(Default, Clone)]
struct Event {
    count: u64,
    presses: u64,
    action: String,
    at: Option<Instant>,
}
#[derive(Default)]
pub(super) struct Windows {
    events: watch::Sender<Event>,
}

fn status() -> Value {
    json!({"ok":true,"running":running(),"autostart":native::starts_at_login()})
}
async fn wait(s: &Session, r: &Input) -> Result {
    let read = |name: &str| {
        r.query.get(name).map_or(Ok(-1), |v| {
            v.parse::<i64>()
                .map_err(|_| Fault::invalid("Use a numeric app request counter."))
        })
    };
    let (seen, panel) = (read("seen")?, read("panel_seen")?);
    let mut rx = s.windows.events.subscribe();
    let current = rx.borrow_and_update().clone();
    if seen >= 0 && seen as u64 == current.count && (panel < 0 || panel as u64 == current.presses) {
        let _ = tokio::time::timeout(Duration::from_secs(24), rx.changed()).await;
    }
    let event = rx.borrow_and_update().clone();
    let action = if event.action.is_empty() {
        "open"
    } else {
        &event.action
    };
    Ok(
        json!({"ok":true,"count":event.count,"action":action,"age":event.at.map_or(-1.,|t|t.elapsed().as_secs_f64()),"panel_presses":event.presses}),
    )
}
/// Starts the desktop app unless it runs.
async fn start_app() -> Result<()> {
    if running() {
        return Ok(());
    }
    let bin = std::env::current_exe()
        .map_err(|_| Fault::failed("Could not locate the app."))?
        .with_file_name(format!("happy-bot{EXE_SUFFIX}"));
    let mut cmd = Command::new(bin);
    cmd.args(["app", "start"]);
    Ok(actions::start(cmd).await?)
}
/// Tells the desktop app, or Plasma's popup, which view to show.
async fn show(s: &Session, action: &str) -> Result {
    if !happy_bot_core::app_action(action) {
        return Err(Fault::invalid("Choose an application view."));
    }
    if action == "fix" {
        // Note the selection now, before the app opens and may take the focus.
        super::selection::capture().await;
    }
    let mut count = 0;
    s.windows.events.send_modify(|v| {
        v.action = action.into();
        v.at = Some(Instant::now());
        v.count += 1;
        count = v.count;
    });
    Ok(json!({"ok":true,"count":count,"running":running()}))
}
/// Shows a view for someone who is not at the computer, so a window has to be there. An
/// open long poll is the app or Plasma's popup. Without either the app is started.
#[cfg(target_os = "linux")]
pub(super) async fn bring(s: &Session, action: &str) -> Result {
    if s.windows.events.receiver_count() == 0 {
        start_app().await?;
    }
    show(s, action).await
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    match r.path.as_str() {
        "/app" => {
            if r.method == "POST" {
                if let Some(value) = r.body.get("autostart") {
                    login(
                        value
                            .as_bool()
                            .ok_or_else(|| Fault::invalid("Select whether to start at login."))?,
                    )?
                }
                if r.flag("start") {
                    start_app().await?;
                }
            }
            Ok(status())
        }
        "/app/show" => {
            let action = r.arg("action");
            let action = if action.is_empty() { "open" } else { action };
            show(s, action).await
        }
        "/app/panel-press" => {
            s.windows.events.send_modify(|v| v.presses += 1);
            Ok(api::ok())
        }
        "/app/wait" => wait(s, r).await,
        "/panel" => native::panel(r).await,
        "/shortcuts" => native::shortcuts(r).await,
        _ => Err(Fault::invalid("Choose a desktop request.")),
    }
}
