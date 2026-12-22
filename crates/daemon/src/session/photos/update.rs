//! Updating Happy Bot's own Immich on request (`happy-bot immich update`,
//! reference `immich_setup.update` with `force`).
//!
//! The newest release comes from GitHub's public release list. Before the
//! running version is replaced, the database is dumped with `pg_dumpall`
//! into `backups` (the newest `BACKUPS_KEPT` kept). If the new version does
//! not answer within `service::START`, the previous version is put back and
//! the backup named, since a database already migrated may need it. Runs
//! under `service::LOCK` and may take an hour for the image download.
use super::{
    super::{
        api::{Fault, Result},
        network, store, units,
    },
    service::{LOCK, PULL_SECONDS, RELEASE, START, UNIT, compose, save_state, state, url, wait},
};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

const BACKUPS_KEPT: usize = 3;

fn newer(tag: &str, than: &str) -> bool {
    let parts = |t: &str| -> Vec<u64> {
        t.trim_start_matches('v')
            .split('.')
            .filter_map(|p| p.parse().ok())
            .collect()
    };
    parts(tag) > parts(than)
}
async fn latest() -> Result<String> {
    let url = network::endpoint("https://api.github.com/repos/immich-app/immich/releases/latest")?;
    let client = network::client(&url, Duration::from_secs(30))?;
    let resp = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "Happy Bot")
        .send()
        .await
        .map_err(network::unreachable)?;
    let v: Value =
        serde_json::from_slice(&network::read(resp, 4 * 1024 * 1024).await?).unwrap_or_default();
    let tag = v["tag_name"].as_str().unwrap_or_default();
    if !tag.starts_with('v')
        || !tag[1..]
            .split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(Fault::failed("Immich's newest release could not be read."));
    }
    Ok(tag.to_owned())
}
fn set_version(current: &Value, version: &str) -> Result<()> {
    let env = PathBuf::from(current["folder"].as_str().unwrap_or_default()).join(".env");
    let text = std::fs::read_to_string(&env).map_err(|_| store::storage())?;
    let lines: Vec<String> = text
        .lines()
        .map(|l| {
            if l.starts_with("IMMICH_VERSION=") {
                format!("IMMICH_VERSION={version}")
            } else {
                l.to_owned()
            }
        })
        .collect();
    store::replace(&env, format!("{}\n", lines.join("\n")).as_bytes())
}
async fn backup(current: &Value) -> Result<PathBuf> {
    let dump = compose(
        current,
        &[
            "exec",
            "-T",
            "database",
            "pg_dumpall",
            "--clean",
            "--if-exists",
            "-U",
            "postgres",
        ],
        1800,
        "The Immich database could not be backed up, so it was not updated.",
    )
    .await?;
    let folder = PathBuf::from(current["folder"].as_str().unwrap_or_default()).join("backups");
    let target = folder.join(format!(
        "immich-{}-{}.sql.gz",
        current["version"].as_str().unwrap_or_default(),
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    ));
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut gz, dump.as_bytes()).map_err(|_| store::storage())?;
    store::replace(&target, &gz.finish().map_err(|_| store::storage())?)?;
    let mut old: Vec<_> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("immich-") && n.ends_with(".sql.gz"))
        })
        .collect();
    old.sort();
    for path in old.iter().rev().skip(BACKUPS_KEPT) {
        let _ = std::fs::remove_file(path);
    }
    Ok(target)
}
/// Move to the newest release now (`happy-bot immich update`); a sentence.
pub(super) async fn update() -> Result<String> {
    let _guard = LOCK.lock().await;
    let mut current = state();
    if current["folder"].as_str().is_none_or(str::is_empty) {
        return Ok("Happy Bot has not set up Immich.".into());
    }
    let newest = latest().await?;
    current["updated"] = json!(store::now());
    let installed = current["version"].as_str().unwrap_or(RELEASE).to_owned();
    if !newer(&newest, &installed) {
        save_state(&current)?;
        return Ok(format!("Immich {installed} is the newest release."));
    }
    let saved = backup(&current).await?;
    set_version(&current, &newest)?;
    let started = async {
        compose(
            &current,
            &["pull"],
            PULL_SECONDS,
            &format!("Immich {newest} could not be downloaded."),
        )
        .await?;
        units::systemctl(&["restart", UNIT]).await;
        wait(&url(&current), START).await
    };
    if let Err(e) = started.await {
        set_version(&current, &installed)?;
        units::systemctl(&["restart", UNIT]).await;
        save_state(&current)?;
        return Ok(format!(
            "Immich {newest} did not start, so {installed} was put back. If Immich does not work now, its database from before the update is saved in {}. ({})",
            saved.display(),
            e.message
        ));
    }
    current["version"] = json!(newest);
    save_state(&current)?;
    Ok(format!(
        "Immich was updated to {newest}. Its database from before is saved in {}.",
        saved.display()
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions_compare_numerically() {
        assert!(super::newer("v3.10.0", "v3.4.2") && !super::newer("v3.4.2", "v3.4.2"));
    }
}
