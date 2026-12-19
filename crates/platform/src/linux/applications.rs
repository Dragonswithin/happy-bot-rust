//! Installed desktop applications as the assistant's application tools see them.
//!
//! This is the KDE reference's `tools/apps.py` catalogue, kept separate from the search
//! launcher catalogue in `quick.rs`, which filters by `OnlyShowIn`, `TryExec` and the
//! current desktop. Here an application is every `.desktop` file below an `applications`
//! folder of `XDG_DATA_HOME`, `XDG_DATA_DIRS` and both Flatpak export roots, searched
//! recursively. A file in a subfolder gets the desktop ID with `/` replaced by `-`. Earlier
//! folders win, so a user's override hides the system entry. Entries that are not
//! applications, have no `Exec`, or are `NoDisplay`/`Hidden` are skipped.
//!
//! Reading is blocking filesystem work bounded by `MAX_FILES` and `MAX_DEPTH`. Each file is
//! read through `read_regular` with a size cap. An unreadable or malformed entry is skipped,
//! never an error. Nothing here evaluates `Exec` or starts a program: callers launch the
//! returned `path` with `gio launch` after their own approval checks.
use super::{home, xdg};
use freedesktop_desktop_entry::DesktopEntry;
use happy_bot_core::read_regular;
use std::{
    collections::{BTreeMap, HashSet},
    env,
    path::{Path, PathBuf},
};

const MAX_FILES: usize = 8192;
const MAX_DEPTH: usize = 4;

/// One launchable application. `id` is the desktop ID including `.desktop`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub generic: String,
    pub keywords: String,
    pub comment: String,
    pub path: PathBuf,
}

/// The user's data folder (`XDG_DATA_HOME`, else `~/.local/share`).
pub fn data_home() -> PathBuf {
    xdg("XDG_DATA_HOME", &home().join(".local/share"))
}

/// Folders searched for applications, in priority order, without duplicates.
pub fn directories() -> Vec<PathBuf> {
    let user = data_home();
    let dirs = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let mut roots = vec![user.clone()];
    roots.extend(dirs.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    roots.push(PathBuf::from("/var/lib/flatpak/exports/share"));
    roots.push(user.join("flatpak/exports/share"));
    let mut seen = Vec::new();
    for root in roots {
        let dir = root.join("applications");
        if !seen.contains(&dir) {
            seen.push(dir);
        }
    }
    seen
}

/// The raw, unlocalized keys of a file's `[Desktop Entry]` group.
pub fn fields(path: &Path) -> Option<BTreeMap<String, String>> {
    let bytes = read_regular(path, 256 * 1024).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let parsed = DesktopEntry::from_str(path, text, Some(&[] as &[&str])).ok()?;
    let group = parsed.groups.desktop_entry()?;
    Some(
        group
            .0
            .iter()
            .map(|(k, (v, _))| (k.clone(), v.clone()))
            .collect(),
    )
}

fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<(String, PathBuf)>) {
    let Ok(items) = dir.read_dir() else { return };
    let mut items: Vec<_> = items.flatten().take(MAX_FILES).collect();
    items.sort_by_key(|item| item.file_name());
    for item in items {
        if out.len() >= MAX_FILES {
            return;
        }
        let name = item.file_name().to_string_lossy().into_owned();
        let path = item.path();
        if item.file_type().is_ok_and(|t| t.is_dir()) {
            if depth < MAX_DEPTH {
                walk(&path, &format!("{prefix}{name}-"), depth + 1, out);
            }
        } else if name.ends_with(".desktop") {
            out.push((format!("{prefix}{name}"), path));
        }
    }
}

fn truthy(map: &BTreeMap<String, String>, key: &str) -> bool {
    map.get(key).is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

/// Launchable applications in `dirs`, sorted by lowercase name.
pub fn installed_in(dirs: &[PathBuf]) -> Vec<Application> {
    let mut found = Vec::new();
    let mut ids = HashSet::new();
    for dir in dirs {
        let mut files = Vec::new();
        walk(dir, "", 0, &mut files);
        for (id, path) in files {
            if ids.contains(&id) {
                continue;
            }
            let Some(map) = fields(&path) else { continue };
            if map.get("Type").map_or("Application", String::as_str) != "Application"
                || map.get("Exec").is_none_or(String::is_empty)
                || truthy(&map, "NoDisplay")
                || truthy(&map, "Hidden")
            {
                continue;
            }
            ids.insert(id.clone());
            let get = |key: &str| map.get(key).cloned().unwrap_or_default();
            found.push(Application {
                name: map.get("Name").cloned().unwrap_or_else(|| id.clone()),
                generic: get("GenericName"),
                keywords: get("Keywords"),
                comment: get("Comment"),
                id,
                path,
            });
        }
    }
    found.sort_by_key(|app| app.name.to_lowercase());
    found
}

/// Launchable applications in the standard folders.
pub fn installed() -> Vec<Application> {
    installed_in(&directories())
}

/// Best matches for `query`, strongest first: exact name or ID, name prefix, then
/// every word somewhere in the name, generic name, keywords or ID.
pub fn matching<'a>(query: &str, apps: &'a [Application]) -> Vec<&'a Application> {
    let text = query.trim().to_lowercase();
    if text.is_empty() {
        return Vec::new();
    }
    let exact: Vec<_> = apps
        .iter()
        .filter(|app| {
            let id = app.id.to_lowercase();
            app.name.to_lowercase() == text || id.strip_suffix(".desktop").unwrap_or(&id) == text
        })
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let prefix: Vec<_> = apps
        .iter()
        .filter(|app| app.name.to_lowercase().starts_with(&text))
        .collect();
    if !prefix.is_empty() {
        return prefix;
    }
    apps.iter()
        .filter(|app| {
            let hay =
                format!("{} {} {} {}", app.name, app.generic, app.keywords, app.id).to_lowercase();
            text.split_whitespace().all(|word| hay.contains(word))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn earlier_folders_win_and_hidden_entries_are_skipped() {
        let root = env::temp_dir().join(format!("happy-bot-apps-{}", std::process::id()));
        let (user, system) = (root.join("user"), root.join("system"));
        fs::create_dir_all(user.join("sub")).unwrap();
        fs::create_dir_all(&system).unwrap();
        let entry = |path: &Path, body: &str| {
            fs::write(path, format!("[Desktop Entry]\n{body}\n")).unwrap();
        };
        entry(&user.join("kate.desktop"), "Name=Kate Mine\nExec=kate");
        entry(&system.join("kate.desktop"), "Name=Kate\nExec=kate");
        entry(&user.join("sub/tool.desktop"), "Name=Tool\nExec=tool");
        entry(
            &system.join("hidden.desktop"),
            "Name=Gone\nExec=x\nNoDisplay=true",
        );
        entry(&system.join("link.desktop"), "Name=Link\nType=Link\nExec=x");
        entry(&system.join("noexec.desktop"), "Name=None");
        let apps = installed_in(&[user, system]);
        let names: Vec<_> = apps
            .iter()
            .map(|a| (a.name.as_str(), a.id.as_str()))
            .collect();
        assert_eq!(
            names,
            [("Kate Mine", "kate.desktop"), ("Tool", "sub-tool.desktop")]
        );
        assert_eq!(matching("kate", &apps)[0].name, "Kate Mine");
        assert_eq!(matching("sub-tool", &apps)[0].name, "Tool");
        assert_eq!(matching("t", &apps)[0].name, "Tool");
        assert!(matching("  ", &apps).is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
