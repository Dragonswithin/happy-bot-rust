//! Find applications, settings and folders by name. Only what the system's
//! `catalog` registers and known folders can turn into launch arguments. The
//! catalog is checked again before a launch.
use super::{
    DesktopPlatform, Native,
    catalog::{catalog, start},
    files,
};
use happy_bot_core::search::{Action, ActionType, Outcome, Problem, Quick};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// One registered entry, with its case-folded name and search words.
pub(crate) struct Entry {
    pub result: Quick,
    pub words: String,
    pub name: String,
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

/// The folders that "Open …" knows by name.
pub const FOLDERS: [&str; 6] = [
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

pub fn activate(action: &Action, folders: &BTreeMap<String, String>) -> Outcome<files::Launch> {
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
            start(action)
        }
        _ => Err(refused),
    }
}
