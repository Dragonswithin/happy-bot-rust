//! Keeping the offline library current: which archives Happy Bot may update,
//! checking them, and the monthly job. Port of the reference `offline_updates.py`.
//!
//! An archive in use is `updatable` when the catalog knows its Kiwix folder and
//! its own folder is Happy Bot's to change (`shelf::updated_elsewhere`). An
//! archive the user opened from elsewhere, or one another updater keeps, is
//! read as it is and never replaced.
//! - `newer` reads Kiwix's listings once per folder and names the archives
//!   with a newer edition, with the new file's exact size;
//! - `manual` is the page's "Check now" and "Download updates" (a queue of
//!   `fetch::Download { existing: true }`);
//! - `set_auto` switches the monthly check, and the automatic download with
//!   it, in the `library` settings; when the timer cannot follow, the setting
//!   is put back and the reason returned;
//! - `scheduled` is the timer's job (`happy-bot library update`). It needs no
//!   running daemon: it reports newer editions for a notification, or, when
//!   automatic downloads are on, fetches them in turn before it returns.
//!
//! Local Only stops every check. Errors are plain messages.
use super::{catalog, fetch, kiwix, queue, schedule, shelf};
use crate::session::Session;
use happy_bot_core::schema::Config;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

type Found = Vec<(shelf::Archive, &'static str)>;
const MISSING: &str = "The archives are missing. Mount their storage or choose their new location in Offline library setup.";

/// `(archive, Kiwix folder)` for each archive in use Happy Bot may update.
pub(super) fn updatable(c: &Config) -> Found {
    shelf::in_use(&shelf::settings(c))
        .into_iter()
        .filter_map(|a| {
            let directory = catalog::directory_for(&a.book);
            (!directory.is_empty() && shelf::updated_elsewhere(&a.folder()).is_empty())
                .then_some((a, directory))
        })
        .collect()
}
fn kept_elsewhere(used: &[shelf::Archive]) -> &'static str {
    used.iter()
        .map(|a| shelf::updated_elsewhere(&a.folder()))
        .find(|r| !r.is_empty())
        .unwrap_or_default()
}
/// `updatable`, or why there is nothing to update.
fn required(c: &Config) -> Result<Found, String> {
    let library = shelf::settings(c);
    if library.books.is_empty() {
        return Err("Choose an archive first.".into());
    }
    let used = shelf::in_use(&library);
    if used.is_empty() {
        return Err(MISSING.into());
    }
    let found = updatable(c);
    if found.is_empty() {
        let reason = kept_elsewhere(&used);
        return Err(if reason.is_empty() {
            "These archives did not come from Kiwix's list, so Happy Bot cannot update them."
        } else {
            reason
        }
        .into());
    }
    Ok(found)
}
/// The archives of `found` Kiwix has a newer edition of.
async fn newer(found: &Found) -> Result<Vec<Value>, String> {
    let mut listings = BTreeMap::new();
    for (_, directory) in found {
        if !listings.contains_key(directory) {
            listings.insert(*directory, kiwix::books(directory, true).await?);
        }
    }
    let mut result = vec![];
    for (archive, directory) in found {
        if let Some(latest) = listings[directory].get(&archive.book)
            && latest.name > archive.name()
        {
            let bytes = kiwix::published_size(directory, &latest.name).await?;
            result.push(
                json!({"book":archive.book,"title":catalog::title(&archive.book),
                "file":latest.name,"bytes":bytes}),
            );
        }
    }
    Ok(result)
}
fn total(available: &[Value]) -> u64 {
    available.iter().filter_map(|i| i["bytes"].as_u64()).sum()
}

/// Check every archive Happy Bot may update, or (`download`) fetch those.
pub(super) async fn manual(s: &Arc<Session>, download: bool) -> Result<Value, String> {
    let c = s.settings().value.clone();
    if c.agent.local_only {
        return Err(
            "Local only is on. Allow internet access in Privacy to check for updates.".into(),
        );
    }
    let found = required(&c)?;
    let available = newer(&found).await?;
    let started = download && !available.is_empty();
    if started {
        let wanted: Vec<&str> = available
            .iter()
            .filter_map(|i| i["book"].as_str())
            .collect();
        let queue = found
            .iter()
            .filter(|(a, _)| wanted.contains(&a.book.as_str()))
            .map(|(a, directory)| fetch::Download {
                book: a.book.clone(),
                directory: (*directory).into(),
                folder: a.folder(),
                existing: true,
            })
            .collect();
        queue::start(s, queue, queue::After::Update)?;
    }
    Ok(json!({"ok":true,"started":started,"bytes":total(&available),"available":available}))
}

/// Switch the monthly check (and automatic download) on or off.
pub(super) async fn set_auto(s: &Session, enabled: bool, download: bool) -> Result<Value, String> {
    if enabled {
        required(&s.settings().value)?;
    }
    let previous = s.settings().value.library.clone().unwrap_or_default();
    let saved = s
        .profile()
        .change(|doc| {
            doc["library"]["auto_update"] = enabled.into();
            doc["library"]["download_monthly"] = (enabled && download).into();
            Ok(())
        })
        .map_err(|e| e.message)?;
    if let Err(problem) = schedule::sync(&saved.value).await {
        let restored = s.profile().change(|doc| {
            let now = &doc["library"];
            if now["auto_update"] == enabled && now["download_monthly"] == (enabled && download) {
                doc["library"]["auto_update"] = previous.auto_update.into();
                doc["library"]["download_monthly"] = previous.download_monthly.into();
            }
            Ok(())
        });
        if let Ok(restored) = restored {
            let _ = schedule::sync(&restored.value).await;
        }
        return Err(problem);
    }
    Ok(json!({"ok":true}))
}

/// The monthly timer's job (see the module docs). `action` is off,
/// local_only, updated_elsewhere, current, available or downloaded.
pub(super) async fn scheduled(c: &Config) -> Value {
    let library = shelf::settings(c);
    if c.agent.local_only {
        return json!({"ok":true,"action":"local_only"});
    }
    if !(library.auto_update && !library.folders.is_empty() && !library.books.is_empty()) {
        return json!({"ok":true,"action":"off"});
    }
    let used = shelf::in_use(&library);
    if used.is_empty() {
        return json!({"ok":false,"error":MISSING});
    }
    let found = updatable(c);
    if found.is_empty() {
        return json!({"ok":true,"action":"updated_elsewhere","reason":kept_elsewhere(&used)});
    }
    if !library.download_monthly {
        return match newer(&found).await {
            Err(e) => json!({"ok":false,"error":e}),
            Ok(available) => json!({"ok":true,
                "action":if available.is_empty() { "current" } else { "available" },
                "bytes":total(&available),"available":available}),
        };
    }
    let (mut files, mut problems) = (vec![], vec![]);
    for (archive, directory) in &found {
        let job = fetch::Download {
            book: archive.book.clone(),
            directory: (*directory).into(),
            folder: archive.folder(),
            existing: true,
        };
        match fetch::update(&job, &fetch::Watch::quiet()).await {
            Ok(fetch::Outcome::Downloaded { file, .. }) => files.push(file),
            Ok(_) => {}
            Err(e) => problems.push(format!("{}: {e}", catalog::title(&archive.book))),
        }
    }
    let mut outcome = json!({"ok":problems.is_empty(),
        "action":if files.is_empty() { "current" } else { "downloaded" },"files":files});
    if !problems.is_empty() {
        outcome["error"] = problems.join("; ").into();
    }
    outcome
}
