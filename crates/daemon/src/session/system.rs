//! Read-only system observations for the System info page and mascot.
//! Reads are bounded and incomplete sources leave an unavailable field.
//! `sample` also raises the hardware alerts: as a notification on the desktop
//! and as news for paired phones, which are the only ones to tell on a
//! computer without a desktop (`always_on`).
use std::{
    fs,
    path::{Path, PathBuf},
};
mod health;

fn paths(dir: impl AsRef<Path>, prefix: &str) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .map(|e| e.path())
        .collect();
    paths.sort();
    paths
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn text(path: impl AsRef<Path>) -> String {
    happy_bot_core::read_regular(path.as_ref(), 2 * 1024 * 1024)
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .unwrap_or_default()
        .trim()
        .to_owned()
}
fn number(path: impl AsRef<Path>) -> Option<i64> {
    text(path).parse().ok()
}

use super::{
    Session,
    api::{self, Fault, Input, Result},
    platform, process, store,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
mod activity;
mod drives;
mod programs;
pub(super) mod readings;
#[derive(Default)]
pub(super) struct Monitor {
    pub(super) icon: super::icon::Activity,
    pub(super) nudges: tokio::sync::Notify,
    drives: Mutex<Vec<serde_json::Value>>,
    access: tokio::sync::Mutex<()>,
    scan: tokio::sync::Notify,
    samples: Mutex<readings::History>,
    programs: Mutex<programs::Programs>,
}
fn cores() -> usize {
    text("/proc/stat")
        .lines()
        .filter(|s| {
            s.strip_prefix("cpu")
                .and_then(|l| l.chars().next())
                .is_some_and(|c| c.is_ascii_digit())
        })
        .count()
        .max(1)
}
/// The latest sensor sample with the user's thresholds, or null before the first.
pub(super) fn health(s: &Session) -> serde_json::Value {
    s.monitor
        .samples
        .lock()
        .map(|h| h.health.clone())
        .unwrap_or_default()
}
pub(super) async fn route(s: Arc<Session>, r: Input) -> Result {
    match r.path.as_str() {
        "/system/overview" => readings::overview(s).await,
        "/system/programs" => {
            api::blocking(move || {
                s.monitor
                    .programs
                    .lock()
                    .map_err(|_| store::storage())?
                    .top(&r)
            })
            .await
        }
        "/system/smart-access" => drives::change(&s, &r).await,
        "/system/stop" => api::blocking(move || stop(&r, &super::turns::Client::Computer)).await,
        _ => Err(Fault::invalid("Unknown system request.")),
    }
}
/// Asks a program from the list to quit, for the computer or a phone.
pub(super) fn stop(r: &Input, client: &super::turns::Client) -> Result {
    programs::stop(r, client)
}
pub(super) async fn notify(title: &str, message: &str, urgency: &str) -> bool {
    let Ok(mut cmd) = process::command("notify-send") else {
        return false;
    };
    let body = message
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    process::run(
        cmd.args([
            "--app-name=Happy Bot",
            &format!("--urgency={urgency}"),
            "--",
            title,
            &body,
        ]),
        &[],
        16384,
        4,
    )
    .await
    .is_ok_and(|v| v.success)
}
pub(super) async fn sample(s: Arc<Session>) {
    tokio::spawn(drives::watch(s.clone()));
    tokio::spawn(activity::watch(s.clone()));
    let mut cues = activity::Cues::default();
    let mut alerts = health::Alerts::default();
    let cpu = text("/proc/cpuinfo");
    let boot = Instant::now();
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        let cpu = cpu.clone();
        let Ok(rows) =
            tokio::task::spawn_blocking(move || health::sensors(Path::new("/sys"), &cpu)).await
        else {
            continue;
        };
        let (latest, pending) = alerts.observe(
            rows,
            s.monitor
                .drives
                .lock()
                .map(|v| v.clone())
                .unwrap_or_default(),
            &s.settings().value.ui,
            boot.elapsed().as_secs_f64(),
            store::now(),
        );
        if let Ok(mut history) = s.monitor.samples.lock() {
            history.record(latest);
            s.monitor
                .icon
                .publish(cues.update(history.current(), boot.elapsed().as_secs_f64()))
        }
        for n in pending {
            s.phones.tell(super::phone::News {
                kind: "alert",
                title: n.title.into(),
                text: n.message.clone(),
                ..Default::default()
            });
            // Without a desktop the phones were the only ones to tell.
            if super::always_on::on() || notify(n.title, &n.message, n.urgency).await {
                alerts.sent(&n)
            }
        }
    }
}
