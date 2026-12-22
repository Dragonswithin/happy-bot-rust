//! Keeping Happy Bot's own picture generator current: a newer
//! stable-diffusion.cpp build, tested, or the old one back (reference
//! `picture_updates.py`).
//!
//! The reviewed model list (`catalog.rs`) pins one stable-diffusion.cpp
//! release. When the project publishes a newer pin, an installed generator
//! (`installed.json`, written by `local::record`) is moved to it at most once
//! a week (`WEEK`; the last check is `checked_at` in `<folder>/updates.json`):
//! the new build is downloaded and checked (`local::prepare_server`), the unit
//! is pointed at it and restarted, and a 256-pixel test picture is made. If
//! any step fails, the unit is pointed back at the old build and restarted,
//! and the old build is kept; after a success the old build's folder is
//! deleted. The model never changes here: a better model only appears as the
//! wizard's `suggestion` (`local::readiness`).
//!
//! `migrate` first brings an install from before `installed.json` existed up
//! to date (its server folder named by release alone, its model recorded
//! only in the unit's `X-HappyBot-Model=`), without downloading anything.
//!
//! `update_loop` is spawned once at daemon start (`session.rs`). It waits
//! `first_delay` and then calls `update_once` every `CHECK` (six hours).
//! `update_once` does nothing under Local Only, without a user service
//! manager or Happy Bot's own unit, or while a picture is being made. It runs
//! as the `picture-update` job, which conflicts with the `pictures` setup job
//! and the `storage` move (each of which also refuses to start while it
//! runs), and it holds `managed::PICTURE_LOCK` while the unit is rewritten and
//! restarted. Outcomes are one line on the daemon's standard error, as the
//! reference reports them to its log.
use super::{catalog, local, making, setup};
use crate::session::{Session, api::Result, managed, platform, store};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// The job name; `setup.rs` and the storage move treat it as a conflict.
pub(in crate::session) const JOB: &str = "picture-update";
const WEEK: f64 = 7. * 86400.;
const CHECK: Duration = Duration::from_secs(6 * 3600);
/// Before the first check of a daemon run. `HAPPY_BOT_PICTURE_UPDATE_DELAY`
/// (seconds) shortens it for the contract tests.
const FIRST_DELAY: Duration = Duration::from_secs(600);
const TEST_SIDE: u32 = 256;

fn first_delay() -> Duration {
    std::env::var("HAPPY_BOT_PICTURE_UPDATE_DELAY")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(FIRST_DELAY, Duration::from_secs)
}

/// `{"release","build","model"}` of what is installed, when it is valid.
pub(super) fn installed(location: &Path) -> Option<Value> {
    let record = store::json(&location.join("installed.json"), Value::Null).ok()?;
    let release = record["release"].as_str()?;
    (catalog::valid_release(release)
        && matches!(record["build"].as_str(), Some("vulkan" | "cpu"))
        && catalog::valid_entry(&record["model"]))
    .then_some(record)
}

/// The folder of a server installed before builds were named by kind.
fn unnamed_build(location: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(location)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            name.starts_with("sd-")
                && !name.ends_with("-vulkan")
                && !name.ends_with("-cpu")
                && !p.is_symlink()
                && p.join("sd-server").is_file()
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

/// Record an install made before `installed.json`; true when it did.
pub(super) async fn migrate(location: &Path, doc: &Value) -> Result<bool> {
    if installed(location).is_some() || managed::unit(managed::PICTURES).is_none() {
        return Ok(false);
    }
    let Some(entry) = catalog::model(doc, &local::running_model()).cloned() else {
        return Ok(false);
    };
    let Some(old) = unnamed_build(location) else {
        return Ok(false);
    };
    let release = old
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("sd-"))
        .filter(|r| catalog::valid_release(r))
        .map(str::to_owned);
    let Some(release) = release else {
        return Ok(false);
    };
    let target = local::server_folder(location, &release, "vulkan");
    fs::rename(&old, &target).map_err(|_| store::storage())?;
    for item in entry["files"].as_array().into_iter().flatten() {
        // Moves a file kept by its name alone into its repository folder.
        local::present(location, item);
    }
    local::record(location, &release, "vulkan", &entry)?;
    let _guard = managed::PICTURE_LOCK.lock().await;
    if setup::write_unit(location, &release, "vulkan", &entry).await? {
        managed::control("restart", managed::PICTURES).await?;
    }
    Ok(true)
}

fn busy(s: &Session) -> bool {
    s.jobs.busy(&[super::setup::JOB, "storage", JOB]) || making::status()["state"] == "working"
}

/// One check; what happened in a line ("" when there was nothing to do).
pub(super) async fn update_once(s: &Arc<Session>, force: bool) -> String {
    let config = s.settings().value.clone();
    if config.agent.local_only
        || platform::files::program("systemctl").is_none()
        || managed::unit(managed::PICTURES).is_none()
        || busy(s)
    {
        return String::new();
    }
    let Ok(work) = s.jobs.start(
        JOB,
        &[super::setup::JOB, "storage"],
        json!({"message":"Checking the picture generator for updates","completed":0,"total":0}),
    ) else {
        return String::new();
    };
    let location = local::folder(&config);
    let outcome = check(s, &work, &location, force).await;
    let line = match outcome {
        Ok(line) => line,
        Err(e) => format!(
            "Checking the picture generator for updates failed: {}",
            e.message
        ),
    };
    work.finish(Ok(json!({"message":line})));
    line
}

async fn check(
    s: &Arc<Session>,
    work: &crate::session::jobs::Work,
    location: &Path,
    force: bool,
) -> Result<String> {
    migrate(location, &catalog::current()).await?;
    let state_path = location.join("updates.json");
    let last = store::json(&state_path, json!({}))
        .ok()
        .and_then(|v| v["checked_at"].as_f64())
        .unwrap_or(0.);
    if !force && store::now() - last < WEEK {
        return Ok(String::new());
    }
    let doc = catalog::refresh(false).await;
    let record = installed(location);
    store::save(&state_path, &json!({"checked_at":store::now() as u64}))?;
    let new = doc["server"]["release"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let Some(record) = record.filter(|r| r["release"] != new.as_str()) else {
        return Ok(String::new());
    };
    let old = record["release"].as_str().unwrap_or_default().to_owned();
    let kind = if record["build"] == "cpu" {
        "cpu"
    } else {
        "vulkan"
    };
    let entry = &record["model"];
    let tried = async {
        local::prepare_server(s, work, location, &doc["server"], kind).await?;
        work.progress("Testing the new picture generator", 0, 0)?;
        let _guard = managed::PICTURE_LOCK.lock().await;
        setup::write_unit(location, &new, kind, entry).await?;
        managed::control("restart", managed::PICTURES).await?;
        let endpoint = setup::wait_ready(location).await?;
        let key = local::api_key(location)?;
        work.until_stop(setup::test_picture(&endpoint, &key, TEST_SIDE))
            .await
            .map(|_| ())
    }
    .await;
    if let Err(error) = tried {
        let _guard = managed::PICTURE_LOCK.lock().await;
        if setup::write_unit(location, &old, kind, entry).await.is_ok() {
            let _ = managed::control("restart", managed::PICTURES).await;
        }
        return Ok(format!(
            "The picture generator could not move to {new}; it stays on {old}. ({})",
            error.message
        ));
    }
    local::record(location, &new, kind, entry)?;
    let previous = local::server_folder(location, &old, kind);
    if !previous.is_symlink() {
        let _ = fs::remove_dir_all(previous);
    }
    Ok(format!(
        "The picture generator was updated from {old} to {new}."
    ))
}

/// The background check, spawned once per daemon run.
pub(in crate::session) async fn update_loop(s: Arc<Session>) {
    tokio::time::sleep(first_delay()).await;
    loop {
        let line = update_once(&s, false).await;
        if !line.is_empty() {
            eprintln!("{line}");
        }
        tokio::time::sleep(CHECK).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry() -> Value {
        let doc = catalog::current();
        doc["models"][0].clone()
    }
    #[test]
    fn only_a_valid_record_counts_as_installed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(installed(dir.path()).is_none());
        local::record(dir.path(), "master-1000-old", "vulkan", &entry()).unwrap();
        assert_eq!(installed(dir.path()).unwrap()["release"], "master-1000-old");
        for bad in [
            json!({"release":"../x","build":"vulkan","model":entry()}),
            json!({"release":"r1","build":"metal","model":entry()}),
            json!({"release":"r1","build":"cpu","model":{"id":"x"}}),
        ] {
            store::save(&dir.path().join("installed.json"), &bad).unwrap();
            assert!(installed(dir.path()).is_none(), "{bad}");
        }
    }
    #[test]
    fn an_unnamed_build_is_found_but_named_ones_are_not() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["sd-r2-vulkan", "sd-r2-cpu", "sd-empty"] {
            fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        fs::write(dir.path().join("sd-r2-vulkan/sd-server"), "").unwrap();
        assert!(unnamed_build(dir.path()).is_none());
        fs::create_dir_all(dir.path().join("sd-master-1000-old")).unwrap();
        fs::write(dir.path().join("sd-master-1000-old/sd-server"), "").unwrap();
        assert_eq!(
            unnamed_build(dir.path()).unwrap(),
            dir.path().join("sd-master-1000-old")
        );
    }
}
