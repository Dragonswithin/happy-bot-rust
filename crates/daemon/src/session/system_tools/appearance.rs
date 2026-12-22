//! Plasma themes and the accent colour, ported from Happy Bot KDE
//! `tools/appearance.py`. Wallpapers belong to the pictures owner, colour
//! schemes to `controls` and mice, touchpads and key repeat to `input`.
//!
//! Themes use the programs Plasma's settings pages call
//! (`plasma-apply-lookandfeel`, `plasma-apply-cursortheme`,
//! `plasma-apply-desktoptheme`, `plasma-changeicons`) and the accent colour
//! `plasma-apply-colorscheme --accent-color`. Icon themes are found by
//! reading `index.theme` files. Every change reads the current value back
//! (the listing's current theme or `kdeglobals`) before reporting success.
//! Global, cursor and Plasma theme changes record the previous theme as
//! undo kind `theme`, which `restore` reapplies.
use super::{Fault, Result, Value, checked, kde};
use crate::session::{platform, undo};
use regex::Regex;
use serde_json::json;
use std::{collections::BTreeMap, path::PathBuf, sync::LazyLock};

pub(super) const NAMES: &[&str] = &["list_themes", "set_theme", "set_accent_color"];
const KINDS: &[&str] = &["global", "cursor", "plasma", "icons"];
const ICON_CHANGERS: &[&str] = &[
    "/usr/lib/plasma-changeicons",
    "/usr/libexec/plasma-changeicons",
];
fn command(kind: &str) -> &'static str {
    match kind {
        "cursor" => "plasma-apply-cursortheme",
        "plasma" => "plasma-apply-desktoptheme",
        _ => "plasma-apply-lookandfeel",
    }
}

/// The value of `key` in `[section]` of a desktop-style INI file.
fn ini<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == format!("[{section}]");
        } else if inside
            && let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            return Some(v.trim());
        }
    }
    None
}
fn data_dirs() -> Vec<PathBuf> {
    std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into())
        .split(':')
        .filter(|s| !s.is_empty())
        .map(|r| PathBuf::from(r).join("icons"))
        .collect()
}
fn read(path: &std::path::Path) -> Option<String> {
    String::from_utf8(happy_bot_core::read_regular(path, 1024 * 1024).ok()?).ok()
}
/// Installed icon themes as `(label, id)`, sorted by label.
fn icon_themes() -> Vec<(String, String)> {
    let home = platform::home();
    let mut roots = vec![
        platform::xdg("XDG_DATA_HOME", &home.join(".local/share")).join("icons"),
        home.join(".icons"),
    ];
    roots.extend(data_dirs());
    let mut names = BTreeMap::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let ident = e.file_name().to_string_lossy().into_owned();
            if names.contains_key(&ident) {
                continue;
            }
            let Some(text) = read(&e.path().join("index.theme")) else {
                continue;
            };
            if ini(&text, "Icon Theme", "Directories").is_none_or(str::is_empty) {
                continue;
            }
            let label = ini(&text, "Icon Theme", "Name")
                .unwrap_or(&ident)
                .to_owned();
            names.insert(ident, label);
        }
    }
    let mut themes: Vec<(String, String)> = names.into_iter().map(|(i, n)| (n, i)).collect();
    themes.sort();
    themes
}
/// `([(label, id)], current id)` for one kind of theme.
async fn themes(kind: &str) -> Result<(Vec<(String, String)>, String)> {
    static LINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*\*\s+(.+?)(?:\s+\[([^\]]+)\])?\s*(\((?i:current).*\))?$").unwrap()
    });
    match kind {
        "icons" => Ok((
            icon_themes(),
            kde::read("kdeglobals", "Icons", "Theme")
                .await
                .unwrap_or_default(),
        )),
        "global" => {
            let ids = checked(command(kind), &["--list"], 20).await?;
            let current = kde::read("kdeglobals", "KDE", "LookAndFeelPackage")
                .await
                .unwrap_or_default();
            Ok((
                ids.lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| (s.to_owned(), s.to_owned()))
                    .collect(),
                current,
            ))
        }
        _ => {
            let mut found = vec![];
            let mut current = String::new();
            for line in checked(command(kind), &["--list-themes"], 20)
                .await?
                .lines()
            {
                if let Some(m) = LINE.captures(line) {
                    let label = m[1].trim().to_owned();
                    let ident = m
                        .get(2)
                        .map_or(label.clone(), |v| v.as_str().trim().to_owned());
                    if m.get(3).is_some() {
                        current = ident.clone()
                    }
                    found.push((label, ident))
                }
            }
            Ok((found, current))
        }
    }
}
fn cursor_description(ident: &str) -> String {
    if ident.is_empty() || ident.contains('/') || matches!(ident, "." | "..") {
        return String::new();
    }
    let roots: Vec<PathBuf> = match std::env::var("XCURSOR_PATH") {
        Ok(p) if !p.is_empty() => p
            .split(':')
            .filter(|s| !s.is_empty())
            .map(|s| match s.strip_prefix("~/") {
                Some(rest) => platform::home().join(rest),
                None => PathBuf::from(s),
            })
            .collect(),
        _ => {
            let home = platform::home();
            let mut r = vec![
                home.join(".icons"),
                platform::xdg("XDG_DATA_HOME", &home.join(".local/share")).join("icons"),
            ];
            r.extend(data_dirs());
            r
        }
    };
    for root in roots {
        let path = root.join(ident).join("index.theme");
        if path.is_file() {
            return read(&path)
                .and_then(|t| ini(&t, "Icon Theme", "Comment").map(str::to_owned))
                .unwrap_or_default();
        }
    }
    String::new()
}
async fn list(args: &Value) -> Result<String> {
    let selected = &args["kind"];
    let kinds: Vec<&str> = match selected.as_str() {
        None if selected.is_null() => KINDS.to_vec(),
        Some(k) if KINDS.contains(&k) => vec![k],
        _ => return Err(Fault::invalid("Choose global, cursor, plasma or icons.")),
    };
    let mut lines = vec![];
    for kind in kinds {
        let (found, current) = themes(kind).await?;
        let title = match kind {
            "icons" => "Icon",
            "global" => "Global",
            "cursor" => "Cursor",
            _ => "Plasma",
        };
        lines.push(format!(
            "{title} themes: {}",
            found
                .iter()
                .map(|(l, i)| format!("{l}{}", if *i == current { " (current)" } else { "" }))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        if kind == "cursor" {
            for (label, ident) in &found {
                let d = cursor_description(ident);
                if !d.is_empty() {
                    lines.push(format!("  {label}: {d}"))
                }
            }
        }
    }
    Ok(lines.join("\n"))
}
async fn set_icons(requested: &str) -> Result<String> {
    let wanted = requested.trim().to_lowercase();
    let changer = platform::files::program("plasma-changeicons")
        .or_else(|| ICON_CHANGERS.iter().map(PathBuf::from).find(|p| p.exists()))
        .ok_or_else(|| Fault::new("unavailable", "plasma-changeicons is not installed."))?;
    let all = icon_themes();
    let ident = match all.iter().find(|(_, i)| i.to_lowercase() == wanted) {
        Some((_, i)) => i.clone(),
        None => {
            let by_label: Vec<&String> = all
                .iter()
                .filter(|(l, _)| l.to_lowercase() == wanted)
                .map(|(_, i)| i)
                .collect();
            if by_label.len() > 1 {
                return Err(Fault::invalid(format!(
                    "Several icon themes have this name. Choose an ID: {}",
                    by_label
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
            by_label
                .first()
                .map_or(requested.trim().to_owned(), |s| (*s).clone())
        }
    };
    let out = crate::session::process::run(
        tokio::process::Command::new(changer).arg(&ident),
        &[],
        1024 * 1024,
        20,
    )
    .await?;
    if !out.success {
        return Err(Fault::failed(super::sentence(
            Some(String::from_utf8_lossy(&out.stderr).trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("plasma-changeicons failed"),
        )));
    }
    let now = kde::read("kdeglobals", "Icons", "Theme")
        .await
        .unwrap_or_default();
    if now != ident {
        return Err(Fault::failed(format!(
            "plasma-changeicons answered, but the icon theme reads {}.",
            if now.is_empty() { "the default" } else { &now }
        )));
    }
    Ok(format!("Icon theme set to {}.", requested))
}
async fn set_theme(args: &Value) -> Result<String> {
    let kind = args["kind"].as_str().unwrap_or_default();
    let requested = args["name"].as_str().unwrap_or_default();
    if kind == "icons" {
        return set_icons(requested).await;
    }
    if !matches!(kind, "global" | "cursor" | "plasma") {
        return Err(Fault::invalid(
            "'kind' must be global, cursor, plasma or icons.",
        ));
    }
    let wanted = requested.trim().to_lowercase();
    let (found, current) = themes(kind).await?;
    let short = wanted.replace(' ', "");
    let ident = found
        .iter()
        .find(|(l, i)| {
            let i = i.to_lowercase();
            wanted == l.to_lowercase() || wanted == i || short == stem(&i)
        })
        .map(|(_, i)| i.clone())
        .ok_or_else(|| {
            Fault::invalid(format!(
                "No {kind} theme named '{wanted}'. Installed: {}",
                found
                    .iter()
                    .map(|(l, _)| l.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })?;
    apply(kind, &ident).await?;
    let mut note = "";
    if !current.is_empty()
        && current != ident
        && undo::record(
            "theme",
            &format!("Changed the {kind} theme from {current}"),
            json!({"kind":kind,"name":current}),
        )
        .is_err()
    {
        note = " Undo could not be saved."
    }
    Ok(format!("The {kind} theme is now {ident}.{note}"))
}
/// Apply a global, cursor or Plasma theme and read the current one back.
async fn apply(kind: &str, ident: &str) -> Result<()> {
    let mut args = vec![];
    if kind == "global" {
        args.push("--apply")
    }
    args.push(ident);
    checked(command(kind), &args, 60).await?;
    let (_, now) = themes(kind).await?;
    if now != ident {
        return Err(Fault::failed(format!(
            "{} answered, but the {kind} theme reads {}.",
            command(kind),
            if now.is_empty() { "nothing" } else { &now }
        )));
    }
    Ok(())
}
/// "org.kde.breezedark.desktop" to "breezedark", as "Breeze Dark" names it.
fn stem(ident: &str) -> &str {
    let rest = ident.strip_prefix("org.kde.").unwrap_or(ident);
    rest.strip_suffix(".desktop").unwrap_or(rest)
}
fn hex_rgb(color: &str) -> Option<String> {
    let hex = color.strip_prefix('#')?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some(format!("{},{},{}", n >> 16, (n >> 8) & 255, n & 255))
}
async fn accent(args: &Value) -> Result<String> {
    let color = args["color"].as_str().unwrap_or_default().trim();
    let hex = color.len() == 7
        && color.starts_with('#')
        && color[1..].bytes().all(|b| b.is_ascii_hexdigit());
    let named = (3..=20).contains(&color.len()) && color.bytes().all(|b| b.is_ascii_alphabetic());
    if !hex && !named {
        return Err(Fault::invalid(
            "'color' must be a colour such as #3daee9 or a name such as orange.",
        ));
    }
    checked("plasma-apply-colorscheme", &["--accent-color", color], 20).await?;
    let now = kde::read("kdeglobals", "General", "AccentColor")
        .await
        .unwrap_or_default();
    let now = now.split(',').map(str::trim).collect::<Vec<_>>().join(",");
    match hex_rgb(color) {
        Some(rgb) if now != rgb => Err(Fault::failed(format!(
            "plasma-apply-colorscheme answered, but the accent colour reads {}.",
            if now.is_empty() { "nothing" } else { &now }
        ))),
        None if now.is_empty() => Err(Fault::failed(
            "plasma-apply-colorscheme answered, but no accent colour is set.",
        )),
        _ => Ok(format!("Accent colour set to {color}.")),
    }
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "list_themes" => list(args).await,
        "set_theme" => set_theme(args).await,
        _ => accent(args).await,
    }
}
pub(super) async fn restore(data: &Value) -> Result<String> {
    let kind = data["kind"].as_str().unwrap_or_default();
    if !matches!(kind, "global" | "cursor" | "plasma") {
        return Err(Fault::invalid("Unknown change."));
    }
    let name = super::text(data, "name")?;
    apply(kind, name).await?;
    Ok(format!("The {kind} theme is {name} again."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn theme_files_and_ids() {
        let text = "[Icon Theme]\nName=Papirus Dark\nDirectories=16x16/apps\n[X]\nName=no";
        assert_eq!(ini(text, "Icon Theme", "Name"), Some("Papirus Dark"));
        assert_eq!(ini(text, "X", "Directories"), None);
        assert_eq!(hex_rgb("#3daee9").unwrap(), "61,174,233");
        assert_eq!(stem("org.kde.breezedark.desktop"), "breezedark");
    }
}
