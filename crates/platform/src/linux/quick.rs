//! Read the desktop application catalog, without evaluating Exec lines. Only
//! registered applications, registered settings modules and known folders can
//! turn into launch arguments. The catalog is checked again before a launch.
use super::{
    DesktopPlatform, Native,
    files::{self, program},
    home, xdg,
};
use freedesktop_desktop_entry::{self as desktop, DesktopEntry};
use happy_bot_core::{
    read_regular,
    search::{Action, ActionType, Outcome, Problem, Quick},
};
use std::{
    collections::{BTreeMap, HashSet},
    env,
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

struct Entry {
    result: Quick,
    words: String,
    name: String,
}
fn entry(path: &Path, locales: &[String], desktops: &[String]) -> Option<Entry> {
    let bytes = read_regular(path, 256 * 1024).ok()?;
    let parsed =
        DesktopEntry::from_str(path, std::str::from_utf8(&bytes).ok()?, Some(locales)).ok()?;
    if parsed.hidden() || parsed.type_() != Some("Application") {
        return None;
    }
    let module = path.file_stem()?.to_str()?;
    let title = parsed.name(locales)?.into_owned();
    let settings = module.starts_with("kcm_")
        && module
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b));
    let (kind, target, subtitle) = if settings {
        (ActionType::Settings, module, "System Settings")
    } else {
        let matches = |desktop: &&str| desktops.iter().any(|d| d.eq_ignore_ascii_case(desktop));
        if parsed.no_display()
            || parsed
                .only_show_in()
                .is_some_and(|v| !v.iter().any(matches))
            || parsed.not_show_in().is_some_and(|v| v.iter().any(matches))
            || parsed
                .try_exec()
                .is_some_and(|name| program(name).is_none())
            || parsed.exec().is_none() && !parsed.dbus_activatable()
        {
            return None;
        }
        (ActionType::Launch, path.to_str()?, "Application")
    };
    let name = caseless::default_case_fold_str(&title);
    let words = caseless::default_case_fold_str(&format!(
        "{title} {} {}",
        parsed.generic_name(locales).unwrap_or_default(),
        parsed.desktop_entry("Keywords").unwrap_or_default()
    ));
    let icon = parsed
        .icon()
        .unwrap_or("application-x-executable")
        .to_owned();
    Some(Entry {
        name,
        words,
        result: Quick {
            id: format!("desktop:{target}"),
            kind: "quick",
            title,
            subtitle: subtitle.to_owned(),
            icon,
            action: Action {
                kind,
                target: target.to_owned(),
            },
        },
    })
}
fn catalog() -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let locales = desktop::get_languages_from_env();
    let desktops = desktop::current_desktop().unwrap_or_default();
    let dirs = env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let user = xdg("XDG_DATA_HOME", &home().join(".local/share"));
    let roots =
        std::iter::once(user).chain(env::split_paths(&dirs).filter(|path| path.is_absolute()));
    let show_settings = program("systemsettings").is_some();
    let show_apps = program("gio").is_some();
    for root in roots {
        let Ok(items) = root.join("applications").read_dir() else {
            continue;
        };
        for item in items.take(4096).flatten() {
            let path = item.path();
            if path.extension().is_none_or(|ext| ext != "desktop") || !seen.insert(item.file_name())
            {
                continue;
            }
            if let Some(row) = entry(&path, &locales, &desktops)
                && if row.result.action.kind == ActionType::Launch {
                    show_apps
                } else {
                    show_settings
                }
            {
                entries.push(row);
            }
        }
    }
    entries
}

type Cache = Option<(Instant, Arc<Vec<Entry>>)>;
static CACHE: Mutex<Cache> = Mutex::new(None);
fn entries() -> Arc<Vec<Entry>> {
    if let Ok(cache) = CACHE.lock()
        && let Some((t, entries)) = cache.as_ref()
        && t.elapsed() < Duration::from_secs(30)
    {
        return entries.clone();
    }
    let entries = Arc::new(catalog());
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((Instant::now(), entries.clone()));
    }
    entries
}

const FOLDERS: [&str; 6] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Music",
    "Pictures",
    "Videos",
];
/// Resolve desktop usage records back through the installed application catalog.
pub fn registered() -> Vec<Quick> {
    entries().iter().map(|e| e.result.clone()).collect()
}

pub fn gather(text: &str, scope: &str) -> Vec<Quick> {
    let mut results = Vec::new();
    let query = caseless::default_case_fold_str(text);
    if query.chars().count() < 2 || scope == "calculate" {
        return results;
    }
    if matches!(scope, "all" | "start" | "commands") {
        for name in FOLDERS {
            let title = format!("Open {name}");
            if title.to_ascii_lowercase().starts_with(&query)
                && (query.starts_with("open ") || scope == "commands")
            {
                results.push(Quick {
                    id: format!("folder:{name}"),
                    kind: "quick",
                    title,
                    subtitle: "Folder shortcut".into(),
                    icon: "folder".into(),
                    action: Action {
                        kind: ActionType::Command,
                        target: name.into(),
                    },
                });
            }
        }
    }
    if scope == "commands" {
        return results;
    }
    let entries = entries();
    let mut matching: Vec<_> = entries
        .iter()
        .filter(|row| {
            query
                .split_whitespace()
                .all(|word| row.words.contains(word))
        })
        .collect();
    matching.sort_by_key(|row| {
        (
            row.name != query,
            !row.name.starts_with(&query),
            &row.name,
            &row.result.id,
        )
    });
    let (mut apps, mut settings) = (5, if scope == "start" { 0 } else { 3 });
    for row in matching {
        let slots = if row.result.action.kind == ActionType::Launch {
            &mut apps
        } else {
            &mut settings
        };
        if *slots > 0 {
            results.push(row.result.clone());
            *slots -= 1;
        }
    }
    results
}

pub fn activate(action: &Action, folders: &BTreeMap<String, String>) -> Outcome<Command> {
    let refused = Problem::invalid("That shortcut is unavailable. Search again.");
    let target = action.target.as_str();
    match action.kind {
        ActionType::Command if FOLDERS.contains(&target) => {
            let resolved = Native.folders(folders);
            let path = resolved.get(target).ok_or(refused)?;
            Ok(files::opener(path, None)?.0)
        }
        ActionType::Launch | ActionType::Settings => {
            if !catalog().iter().any(|item| item.result.action == *action) {
                return Err(refused);
            }
            let mut cmd = if action.kind == ActionType::Launch {
                let mut cmd = Command::new(program("gio").ok_or(refused)?);
                cmd.arg("launch");
                cmd
            } else {
                Command::new(program("systemsettings").ok_or(refused)?)
            };
            cmd.arg(target);
            Ok(cmd)
        }
        _ => Err(refused),
    }
}
