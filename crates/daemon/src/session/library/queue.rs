//! The offline library's background downloads: one queue at a time, with
//! progress the setup page follows. Port of the reference `offline_downloads.py`.
//!
//! A queue is the daemon's `library` job (`jobs::Jobs`), which conflicts with a
//! `storage` move both ways (`storage/relocate.rs` lists `library`), so
//! archives never download into a folder that is being moved. It runs on a
//! Tokio task and fetches each `fetch::Download` in turn through
//! `fetch::update`. Setup's picks (`After::PutInUse`) put each archive in use
//! as soon as it is checked (`setup::apply`), so a stopped or failed queue keeps
//! what finished; the first archive of a library without a reader starts the
//! reader once to prove it works. Updates (`After::Update`) only replace files;
//! the Rust reader starts per call, so nothing needs restarting.
//!
//! `snapshot` is the reference `download` shape for `GET /library`: `state`
//! (idle, downloading, checking_mirrors, verifying, done, failed or stopped),
//! the book and its title, its place in the queue and bytes done. One failing
//! download is recorded and the queue goes on; the final message names what is
//! ready and what is not. `cancel`, turning Local Only on or turning the
//! library off stops the queue between chunks and keeps the partial file; a
//! stopped queue is reported as `stopped` and plays no sound. Otherwise one
//! sound plays for the outcome.
use super::{
    catalog,
    fetch::{self, Download, Outcome, Watch},
    setup,
};
use crate::session::{Session, api::Fault, sounds};
use serde_json::{Value, json};
use std::sync::Arc;

/// What happens after each download of a queue.
#[derive(Clone, Copy)]
pub(super) enum After {
    PutInUse { auto_update: bool },
    Update,
}

/// Start downloading `downloads` in the background; refused while a queue or
/// a storage move runs.
pub(super) fn start(
    s: &Arc<Session>,
    downloads: Vec<Download>,
    after: After,
) -> Result<(), String> {
    let first = downloads
        .first()
        .ok_or("Choose at least one archive to download.")?;
    let data = json!({"phase":"downloading","book":first.book,"title":catalog::title(&first.book),
        "index":1,"count":downloads.len(),"done_bytes":0,"total_bytes":0,"message":"Starting…"});
    let work = s.jobs.start("library", &["storage"], data).map_err(|_| {
        if s.jobs.busy(&["storage"]) {
            "Wait for the storage move to finish before starting this download."
        } else {
            "A download is already running."
        }
        .to_owned()
    })?;
    let s = s.clone();
    tokio::spawn(async move {
        let probe = work.probe();
        let (report, check, session) = (probe.clone(), probe, s.clone());
        let watch = Watch {
            report: Arc::new(move |v| report.update(v)),
            stopped: Arc::new(move || {
                check.check().is_err() || session.settings().value.agent.local_only
            }),
        };
        let count = downloads.len();
        let (mut finished, mut failed) = (vec![], vec![]);
        for (index, download) in downloads.iter().enumerate() {
            let title = catalog::title(&download.book);
            work.update(
                json!({"phase":"downloading","book":download.book,"title":title,
                "index":index + 1,"count":count,"done_bytes":0,"total_bytes":0,"message":""}),
            );
            let first = finished.is_empty() && super::configured(&s.settings().value).is_empty();
            match one(&s, download, after, first, &watch).await {
                Ok(()) => finished.push(title),
                Err(e) if (watch.stopped)() => {
                    work.finish(Err(Fault::new("stopped", e)));
                    return;
                }
                Err(e) => failed.push(format!("{title}: {e}")),
            }
        }
        let ui = s.settings().value.ui.clone();
        if !failed.is_empty() {
            let ready = if finished.is_empty() {
                String::new()
            } else {
                format!("Ready: {}. ", finished.join(", "))
            };
            work.finish(Err(Fault::new(
                "failed",
                format!("{ready}Not downloaded: {}", failed.join("; ")),
            )));
            sounds::cue(&ui, "error").await;
            return;
        }
        let message = if downloads.iter().all(|d| d.existing) {
            "Your offline library is up to date.".to_owned()
        } else if finished.len() == 1 {
            format!("{} is ready.", finished[0])
        } else {
            format!(
                "{} archives are ready: {}.",
                finished.len(),
                finished.join(", ")
            )
        };
        work.finish(Ok(json!({"message":message})));
        sounds::cue(&ui, "background").await;
    });
    Ok(())
}

async fn one(
    s: &Session,
    download: &Download,
    after: After,
    first: bool,
    watch: &Watch,
) -> Result<(), String> {
    if fetch::update(download, watch).await? == Outcome::Busy {
        return Err(
            "An update is already running for this folder. Try again when it finishes.".into(),
        );
    }
    if let After::PutInUse { auto_update } = after
        && !download.existing
    {
        setup::apply(
            s,
            &download.folder,
            std::slice::from_ref(&download.book),
            auto_update,
            first,
        )
        .await?;
    }
    Ok(())
}

/// Stop the running queue, if any, keeping what was downloaded.
pub(super) fn cancel(s: &Session) {
    s.jobs.cancel("library");
}
/// The queue's progress in the reference `download` shape.
pub(super) fn snapshot(s: &Session) -> Value {
    let v = s.jobs.status("library");
    let state = match v["state"].as_str() {
        Some("working") => v["phase"].as_str().unwrap_or("downloading"),
        Some("done") => "done",
        Some("failed") if v["code"] == "stopped" => "stopped",
        Some("failed") => "failed",
        _ => "idle",
    };
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let number = |k: &str| v[k].as_u64().unwrap_or(0);
    json!({"state":state,"book":text("book"),"title":text("title"),"index":number("index"),
        "count":number("count"),"done_bytes":number("done_bytes"),"total_bytes":number("total_bytes"),
        "message":text("message")})
}
