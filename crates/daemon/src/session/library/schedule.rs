//! The monthly offline library update timer, kept in step with the settings.
//! Port of the reference `offline_library.sync_timer` and `user_timers.py`.
//!
//! While `library.auto_update` is on and archives are in use, the user's
//! systemd directory (`managed::dir`) holds `happy-bot-library-update.service`
//! and `.timer`, both marked `X-HappyBot=yes`. The timer fires monthly
//! (`CALENDAR`, `Persistent=true`) and the oneshot service runs
//! `happy-bot library update` from the user's `PATH` (else
//! `~/.local/bin/happy-bot`), which works without the daemon. Otherwise no
//! such unit exists. A unit left by the Wikipedia-only version (kind
//! `wikipedia`) is always removed. Only files named `happy-bot-<kind>-*` that
//! carry the marker are touched.
//!
//! `sync` runs after every library settings change and once when the daemon
//! starts. It rewrites unit files only when their text changed, then runs
//! `systemctl --user daemon-reload` and `enable --now`, or `disable --now`
//! before removing units. A failure is returned and kept for `GET /library`
//! (`error`) in the reference wording; the next successful sync clears it.
use super::shelf;
use crate::session::{managed, platform, platform::files, process, store};
use happy_bot_core::schema::Config;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

const PREFIX: &str = "happy-bot-";
const MARKER: &str = "X-HappyBot=yes";
const KIND: &str = "library";
const LEGACY_KIND: &str = "wikipedia";
const NAME: &str = "happy-bot-library-update";
/// Monthly; Kiwix publishes new builds every few months.
const CALENDAR: &str = "*-*-05 04:30:00";
const DESCRIPTION: &str = "Happy Bot: check for newer offline library editions";
static ERROR: Mutex<String> = Mutex::new(String::new());
static SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Why the last sync failed, or "".
pub(super) fn error() -> String {
    ERROR.lock().unwrap().clone()
}

/// One `ExecStart=` argument, quoted so systemd passes it unchanged.
fn quote(argument: &str) -> String {
    let escaped = argument
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('%', "%%")
        .replace('$', "$$");
    format!("\"{escaped}\"")
}
fn launcher() -> PathBuf {
    files::program("happy-bot").unwrap_or_else(|| platform::home().join(".local/bin/happy-bot"))
}
/// The service and timer text for the monthly job.
pub(super) fn units(launcher: &Path) -> (String, String) {
    let command = [&launcher.to_string_lossy(), "library", "update"]
        .map(quote)
        .join(" ");
    let service = format!(
        "[Unit]\nDescription={DESCRIPTION}\n{MARKER}\nX-HappyBotRust=yes\n\n[Service]\nType=oneshot\nExecStart={command}\n"
    );
    let timer = format!(
        "[Unit]\nDescription={DESCRIPTION}\n{MARKER}\nX-HappyBotRust=yes\n\n[Timer]\nOnCalendar={CALENDAR}\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n"
    );
    (service, timer)
}
/// Happy Bot's unit files of one kind, grouped by unit name.
fn owned(dir: &Path, kind: &str) -> Vec<(String, Vec<PathBuf>)> {
    let prefix = format!("{PREFIX}{kind}-");
    let mut found: Vec<(String, Vec<PathBuf>)> = vec![];
    let mut entries: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let marked = store::bytes(&path, 65536)
            .ok()
            .flatten()
            .is_some_and(|b| String::from_utf8_lossy(&b).contains(MARKER));
        if !name.starts_with(&prefix) || !path.is_file() || !marked {
            continue;
        }
        let unit = name.rsplit_once('.').map_or(name, |(u, _)| u).to_owned();
        match found.iter_mut().find(|(u, _)| *u == unit) {
            Some((_, paths)) => paths.push(path),
            None => found.push((unit, vec![path])),
        }
    }
    found
}
async fn systemctl(args: &[&str]) -> Result<(), String> {
    let mut all = vec!["--user"];
    all.extend(args);
    process::text("systemctl", &all)
        .await
        .map(|_| ())
        .map_err(|e| e.message)
}
async fn remove(dir: &Path, kind: &str) -> Result<bool, String> {
    let units = owned(dir, kind);
    for (unit, paths) in &units {
        systemctl(&["disable", "--now", &format!("{unit}.timer")]).await?;
        for path in paths {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    Ok(!units.is_empty())
}
fn write(path: &Path, text: &str) -> Result<bool, String> {
    if fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(false);
    }
    store::mkdir(path.parent().unwrap_or(Path::new("/"))).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())?;
    Ok(true)
}
async fn apply(c: &Config) -> Result<(), String> {
    let dir = managed::dir();
    let removed = remove(&dir, LEGACY_KIND).await?;
    let library = shelf::settings(c);
    let wanted = library.auto_update && !library.books.is_empty() && !library.folders.is_empty();
    if !wanted {
        if remove(&dir, KIND).await? || removed {
            systemctl(&["daemon-reload"]).await?;
        }
        return Ok(());
    }
    let (service, timer) = units(&launcher());
    let changed = write(&dir.join(format!("{NAME}.service")), &service)?
        | write(&dir.join(format!("{NAME}.timer")), &timer)?;
    if changed || removed {
        systemctl(&["daemon-reload"]).await?;
    }
    systemctl(&["enable", "--now", &format!("{NAME}.timer")]).await
}
/// Have the monthly timer exactly when updates are on (see the module docs).
pub(super) async fn sync(c: &Config) -> Result<(), String> {
    let _one = SYNC.lock().await;
    let result = apply(c)
        .await
        .map_err(|e| format!("Could not apply the monthly offline library schedule: {e}"));
    *ERROR.lock().unwrap() = result.clone().err().unwrap_or_default();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_run_the_cli_monthly_and_quote_its_path() {
        let (service, timer) = units(Path::new("/opt/Happy Bot/100%/happy-bot"));
        assert!(service.contains("X-HappyBot=yes"));
        assert!(
            service
                .contains("ExecStart=\"/opt/Happy Bot/100%%/happy-bot\" \"library\" \"update\"\n")
        );
        assert!(timer.contains("OnCalendar=*-*-05 04:30:00\nPersistent=true"));
        assert_eq!(quote("a\"b$c\\"), "\"a\\\"b$$c\\\\\"");
    }

    #[test]
    fn only_marked_units_of_one_kind_are_owned() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        fs::write(d.join("happy-bot-library-update.service"), "X-HappyBot=yes").unwrap();
        fs::write(d.join("happy-bot-library-update.timer"), "X-HappyBot=yes").unwrap();
        fs::write(d.join("happy-bot-library-other.timer"), "not ours").unwrap();
        fs::write(d.join("happy-bot-wikipedia-update.timer"), "X-HappyBot=yes").unwrap();
        let found = owned(d, KIND);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, NAME);
        assert_eq!(found[0].1.len(), 2);
        assert_eq!(owned(d, LEGACY_KIND)[0].0, "happy-bot-wikipedia-update");
    }
}
