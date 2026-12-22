//! Make sure an installed application shows up in the Plasma launcher. Port of the KDE
//! reference's `tools/app_visibility.py`.
//!
//! The launcher lists an application only when its `.desktop` entry is in a folder the
//! running Plasma shell searches (its `XDG_DATA_DIRS`, plus the user's data folder) and in
//! the KDE menu cache (`~/.cache/ksycoca6_*`, keyed by that folder list). Both can be stale
//! after an install, most often after the first per-user Flatpak install.
//!
//! `verify_app_install` (read) finds the entry through `platform::applications`, compares its
//! root with the shell's environment from `/proc/<pid>/environ` and looks for the desktop ID
//! (UTF-16BE, as ksycoca stores it) in a cache written after the entry. `refresh_app_menu`
//! (change) rebuilds the cache with `kbuildsycoca6` for the session manager's folder list.
//! When the shell misses a folder that holds applications, it updates the user manager's
//! environment and sets `RESTART_PENDING`; `after_turn` then restarts
//! `plasma-plasmashell.service` `RESTART_DELAY` after the request ends, because restarting
//! during the request would close the popup's connection. Programs run through `host`; file
//! scans run on the blocking pool. A missing shell or cache tool is reported, never guessed.
use super::super::{api, platform};
use super::{Fault, Result, Value, apps, host};
use happy_bot_platform::applications::{self, Application};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, SystemTime},
};

pub(super) const NAMES: &[&str] = &["verify_app_install", "refresh_app_menu"];
const DEFAULT_DATA_DIRS: [&str; 2] = ["/usr/local/share", "/usr/share"];
const RESTART_DELAY: Duration = Duration::from_secs(2);
static RESTART_PENDING: AtomicBool = AtomicBool::new(false);

fn split(value: &str) -> Vec<String> {
    value
        .split(':')
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches('/').to_owned())
        .collect()
}

fn data_home() -> String {
    applications::data_home()
        .to_string_lossy()
        .trim_end_matches('/')
        .to_owned()
}

fn flatpak_dirs() -> [String; 2] {
    [
        platform::home()
            .join(".local/share/flatpak/exports/share")
            .to_string_lossy()
            .into_owned(),
        "/var/lib/flatpak/exports/share".into(),
    ]
}

/// The session's application folder list (the user manager's environment), plus Flatpak's.
async fn session_data_dirs() -> Vec<String> {
    let out = host::run(&["systemctl", "--user", "show-environment"], 5).await;
    let value = out
        .stdout
        .lines()
        .find_map(|l| l.strip_prefix("XDG_DATA_DIRS="))
        .unwrap_or_default();
    let mut dirs = split(value);
    if dirs.is_empty() {
        dirs = DEFAULT_DATA_DIRS.map(String::from).to_vec();
    }
    for extra in flatpak_dirs() {
        if !dirs.contains(&extra) && Path::new(&extra).is_dir() {
            dirs.insert(0, extra);
        }
    }
    dirs
}

/// The folders the running Plasma shell searches, or None when it is not running.
async fn shell_data_dirs() -> Option<Vec<String>> {
    let uid = platform::uid().to_string();
    let out = host::run(&["pgrep", "-u", &uid, "-x", "plasmashell"], 5).await;
    let pid = out
        .stdout
        .split_whitespace()
        .find(|s| s.bytes().all(|b| b.is_ascii_digit()))?
        .to_owned();
    let environ = fs::read(format!("/proc/{pid}/environ")).ok()?;
    let value = environ
        .split(|b| *b == 0)
        .find_map(|item| item.strip_prefix(b"XDG_DATA_DIRS="))
        .map(|v| String::from_utf8_lossy(v).into_owned())
        .unwrap_or_default();
    let dirs = split(&value);
    Some(if dirs.is_empty() {
        DEFAULT_DATA_DIRS.map(String::from).to_vec()
    } else {
        dirs
    })
}

/// Whether a menu cache written at or after `since` lists `desktop_id`.
fn menu_cache_contains(desktop_id: &str, since: SystemTime) -> bool {
    let id = desktop_id.strip_suffix(".desktop").unwrap_or(desktop_id);
    let needle: Vec<u8> = id.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let cache = platform::home().join(".cache");
    fs::read_dir(cache)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("ksycoca6_"))
        .any(|e| {
            e.metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t >= since)
                && happy_bot_core::read_regular(&e.path(), 512 * 1024 * 1024)
                    .is_ok_and(|data| data.windows(needle.len()).any(|w| w == needle))
        })
}

async fn rebuild_menu_cache(dirs: &[String]) -> bool {
    let Ok(mut cmd) = super::super::process::command("kbuildsycoca6") else {
        return false;
    };
    cmd.env("XDG_DATA_DIRS", dirs.join(":"));
    super::super::process::run(&mut cmd, &[], 1024 * 1024, 60)
        .await
        .is_ok_and(|out| out.success)
}

async fn find(name: &str) -> Result<Application> {
    if name.trim().is_empty() {
        return Err(Fault::failed(
            "'name' is required: the application's name, for example 'Ladybird'",
        ));
    }
    let catalogue = apps::catalogue().await?;
    applications::matching(name, &catalogue)
        .first()
        .map(|a| (*a).clone())
        .ok_or_else(|| {
            Fault::failed(format!(
                "No launcher entry for '{name}' exists in any application folder. Either the install did not \
                 finish, or the package has no desktop entry (check that the package is installed and how it \
                 is started)."
            ))
        })
}

fn root_of(entry: &Path) -> String {
    let parts: Vec<_> = entry.components().collect();
    let index = parts
        .iter()
        .rposition(|c| c.as_os_str() == "applications")
        .unwrap_or(parts.len());
    parts[..index]
        .iter()
        .collect::<PathBuf>()
        .to_string_lossy()
        .trim_end_matches('/')
        .to_owned()
}

fn how_to_open(app: &Application) -> String {
    format!(
        "Open it from the application launcher by searching for “{}”.",
        app.name
    )
}

fn command_only(name: &str) -> Option<String> {
    let command = name.trim();
    let valid = regex::Regex::new(r"^\w[\w.+-]*$").ok()?;
    if !valid.is_match(command) {
        return None;
    }
    let exe = platform::files::program(command)
        .or_else(|| platform::files::program(&command.to_lowercase()))?;
    Some(format!(
        "Found executable {} on PATH. No launcher entry for '{command}' was found. A menu refresh indexes \
         existing entries and cannot create this missing launcher. The executable's package ownership was \
         not checked.",
        exe.display()
    ))
}

async fn verify(name: &str) -> Result<String> {
    let app = match find(name).await {
        Ok(app) => app,
        Err(e) => return command_only(name).ok_or(e),
    };
    let root = root_of(&app.path);
    let mut lines = vec![format!(
        "Found {}: launcher entry {}.",
        app.name,
        app.path.display()
    )];
    let Some(dirs) = shell_data_dirs().await else {
        lines.push("The Plasma shell is not running, so the launcher could not be checked.".into());
        return Ok(lines.join("\n"));
    };
    let searched = root == data_home() || dirs.contains(&root);
    let (id, path) = (app.id.clone(), app.path.clone());
    let cached = api::blocking(move || {
        let since = fs::metadata(&path)
            .and_then(|m| m.modified())
            .map_or(SystemTime::UNIX_EPOCH, |t| t - Duration::from_secs(1));
        Ok(menu_cache_contains(&id, since))
    })
    .await?;
    lines.push(if searched && cached {
        format!("It is visible in the launcher. {}", how_to_open(&app))
    } else if !searched {
        format!("NOT visible yet: the running Plasma shell does not search {root}.")
    } else {
        "NOT visible yet: the menu cache has not picked it up.".into()
    });
    Ok(lines.join("\n"))
}

async fn refresh(name: Option<&str>) -> Result<String> {
    let app = match name {
        Some(n) => Some(find(n).await?),
        None => None,
    };
    let dirs = session_data_dirs().await;
    let shell = shell_data_dirs().await;
    let missing: Vec<String> = match &shell {
        Some(searched) => dirs
            .iter()
            .filter(|d| !searched.contains(d) && Path::new(d).join("applications").is_dir())
            .cloned()
            .collect(),
        None => Vec::new(),
    };
    let started = SystemTime::now() - Duration::from_secs(1);
    if !rebuild_menu_cache(&dirs).await {
        return Err(Fault::failed(
            "the menu cache could not be rebuilt (kbuildsycoca6 failed or is missing)",
        ));
    }
    let mut report = vec!["Rebuilt the application menu cache.".to_owned()];
    if let Some(app) = &app {
        let id = app.id.clone();
        if !api::blocking(move || Ok(menu_cache_contains(&id, started))).await? {
            return Err(Fault::failed(format!(
                "the rebuilt menu cache still does not list {} ({})",
                app.name,
                app.path.display()
            )));
        }
        report.push(format!("{} is in it.", app.name));
    }
    if !missing.is_empty() {
        let value = format!("XDG_DATA_DIRS={}", dirs.join(":"));
        host::run(&["systemctl", "--user", "set-environment", &value], 5).await;
        RESTART_PENDING.store(true, Ordering::SeqCst);
        report.push(format!(
            "The running Plasma shell does not search {}, so the panel will restart about {} seconds after \
             this request ends (it flickers briefly). Tell the user.",
            missing.join(", "),
            RESTART_DELAY.as_secs()
        ));
    }
    if let Some(app) = &app {
        report.push(format!(
            "{}{}",
            how_to_open(app),
            if missing.is_empty() {
                ""
            } else {
                " (after the panel restarts)"
            }
        ));
    }
    Ok(report.join(" "))
}

/// Restart the Plasma shell if `refresh_app_menu` asked for it during the turn that just
/// ended. Returns whether a restart was scheduled.
pub(in super::super) fn after_turn() -> bool {
    if !RESTART_PENDING.swap(false, Ordering::SeqCst) {
        return false;
    }
    tokio::spawn(async {
        tokio::time::sleep(RESTART_DELAY).await;
        host::run(
            &[
                "systemctl",
                "--user",
                "restart",
                "plasma-plasmashell.service",
            ],
            30,
        )
        .await;
    });
    true
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    let wanted = args["name"].as_str().filter(|s| !s.is_empty());
    match name {
        "verify_app_install" => verify(wanted.unwrap_or_default()).await,
        "refresh_app_menu" => refresh(wanted).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_and_folder_lists() {
        assert_eq!(
            root_of(Path::new(
                "/var/lib/flatpak/exports/share/applications/org.x.desktop"
            )),
            "/var/lib/flatpak/exports/share"
        );
        assert_eq!(split("/a/:/b::"), ["/a", "/b"]);
    }
}
