//! Read the desktop application catalog, without evaluating Exec lines.
//!
//! `windows/catalog.rs` offers the same functions to the shared `quick` module,
//! which ranks the entries and asks again before a launch. An entry is a
//! registered application or a registered settings module.
use super::super::{
    files::{Launch, program},
    quick::Entry,
    xdg,
};
use super::home;
use freedesktop_desktop_entry::{self as desktop, DesktopEntry};
use happy_bot_core::{
    read_regular,
    search::{Action, ActionType, Outcome, Problem, Quick},
};
use std::{collections::HashSet, env, path::Path, process::Command};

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
pub(crate) fn catalog() -> Vec<Entry> {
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

/// The command for an entry that is still in the catalog.
pub(crate) fn start(action: &Action) -> Outcome<Launch> {
    let refused = Problem::invalid("That shortcut is unavailable. Search again.");
    let mut cmd = if action.kind == ActionType::Launch {
        let mut cmd = Command::new(program("gio").ok_or(refused)?);
        cmd.arg("launch");
        cmd
    } else {
        Command::new(program("systemsettings").ok_or(refused)?)
    };
    cmd.arg(&action.target);
    Ok(cmd)
}
