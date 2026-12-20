//! Default-application and autostart tools. Port of the KDE reference's `tools/defaults.py`.
//!
//! Default applications are the freedesktop MIME associations, read with `xdg-mime query
//! default` and written with `xdg-mime default`, which edits the user's `mimeapps.list` like
//! System Settings does. Common words map to MIME types (`KINDS`); a raw MIME type such as
//! `text/markdown` works too. Applications are matched by name through
//! `platform::applications`, like `launch_application`.
//!
//! Autostart entries are `.desktop` files in `$XDG_CONFIG_HOME/autostart`. `add_autostart`
//! copies the application's own entry there and never replaces an existing file.
//! `remove_autostart` (catalogue risk `danger`) moves exactly one matching entry to the trash
//! with `gio trash`, so it can be restored. Ambiguous or missing names fail with the current
//! list. File work runs on the blocking pool; programs run through `host`.
use super::super::{api, platform};
use super::{Fault, Result, Value, apps, host};
use happy_bot_platform::applications;
use std::{fs, path::PathBuf};

pub(super) const NAMES: &[&str] = &[
    "default_applications",
    "set_default_application",
    "list_autostart",
    "add_autostart",
    "remove_autostart",
];
const KINDS: [(&str, &[&str]); 9] = [
    (
        "browser",
        &[
            "x-scheme-handler/http",
            "x-scheme-handler/https",
            "text/html",
        ],
    ),
    ("email", &["x-scheme-handler/mailto"]),
    ("pdf", &["application/pdf"]),
    (
        "images",
        &["image/png", "image/jpeg", "image/webp", "image/gif"],
    ),
    ("music", &["audio/mpeg", "audio/flac", "audio/ogg"]),
    ("video", &["video/mp4", "video/x-matroska", "video/webm"]),
    ("text", &["text/plain"]),
    ("folders", &["inode/directory"]),
    ("terminal", &[]),
];

fn autostart_dir() -> PathBuf {
    platform::xdg("XDG_CONFIG_HOME", &platform::home().join(".config")).join("autostart")
}

fn mime_types(kind: &str) -> Result<Vec<String>> {
    let kind = kind.trim().to_lowercase();
    if let Some((_, types)) = KINDS.iter().find(|(k, t)| *k == kind && !t.is_empty()) {
        return Ok(types.iter().map(|s| (*s).to_owned()).collect());
    }
    if kind.contains('/') {
        return Ok(vec![kind]);
    }
    let names = KINDS
        .iter()
        .filter(|(_, t)| !t.is_empty())
        .map(|(k, _)| *k)
        .collect::<Vec<_>>()
        .join(", ");
    Err(Fault::failed(format!(
        "'kind' must be one of {names}, or a MIME type like text/markdown"
    )))
}

async fn default_applications(args: &Value) -> Result<String> {
    let kinds: Vec<String> = match args["kind"].as_str().filter(|s| !s.is_empty()) {
        Some(kind) => vec![kind.to_owned()],
        None => KINDS
            .iter()
            .filter(|(_, t)| !t.is_empty())
            .map(|(k, _)| (*k).to_owned())
            .collect(),
    };
    let mut lines = Vec::new();
    for kind in kinds {
        let first = mime_types(&kind)?.remove(0);
        let found = host::checked(&["xdg-mime", "query", "default", &first], 20).await?;
        let shown = if found.is_empty() {
            "(none set)"
        } else {
            &found
        };
        lines.push(format!("{kind}: {shown}"));
    }
    Ok(lines.join("\n"))
}

async fn set_default_application(args: &Value) -> Result<String> {
    let kind = args["kind"].as_str().unwrap_or_default();
    let name = args["application"].as_str().unwrap_or_default().trim();
    let types = mime_types(kind)?;
    let catalogue = apps::catalogue().await?;
    let matches = applications::matching(name, &catalogue);
    let [app] = matches.as_slice() else {
        let options = matches
            .iter()
            .take(8)
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(Fault::failed(format!(
            "'{name}' matches {} applications ({}); give the exact name",
            matches.len(),
            if options.is_empty() { "none" } else { &options }
        )));
    };
    let mut command = vec!["xdg-mime", "default", app.id.as_str()];
    command.extend(types.iter().map(String::as_str));
    host::checked(&command, 20).await?;
    Ok(format!("{} now opens {kind}.", app.name))
}

fn autostart_entries() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(autostart_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "desktop"))
        .take(4096)
        .collect();
    paths.sort();
    paths
}

fn list_autostart() -> String {
    let mut lines = Vec::new();
    for path in autostart_entries() {
        let Some(map) = applications::fields(&path) else {
            continue;
        };
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let off = map
            .get("Hidden")
            .is_some_and(|v| v.eq_ignore_ascii_case("true"))
            || map
                .get("X-KDE-autostart-enabled")
                .is_some_and(|v| v == "false");
        lines.push(format!(
            "{} [{}]{}",
            map.get("Name").unwrap_or(&stem),
            path.file_name().unwrap_or_default().to_string_lossy(),
            if off { " (switched off)" } else { "" }
        ));
    }
    format!(
        "Starts at login:\n{}",
        if lines.is_empty() {
            "nothing".into()
        } else {
            lines.join("\n")
        }
    )
}

async fn add_autostart(args: &Value) -> Result<String> {
    let name = args["application"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let catalogue = apps::catalogue().await?;
    let matches = applications::matching(&name, &catalogue);
    let [app] = matches.as_slice() else {
        return Err(Fault::failed(format!(
            "'{name}' matches {} applications; give the exact name",
            matches.len()
        )));
    };
    let app = (*app).clone();
    super::gate::commit(move || {
        let folder = autostart_dir();
        let failed = |e: std::io::Error| Fault::failed(e.to_string());
        fs::create_dir_all(&folder).map_err(failed)?;
        let target = folder.join(&app.id);
        if target.exists() {
            return Ok(format!("{} already starts at login.", app.name));
        }
        let data = happy_bot_core::read_regular(&app.path, 1024 * 1024).map_err(failed)?;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &data))
            .map_err(failed)?;
        Ok(format!("{} will start at login.", app.name))
    })
    .await
}

async fn remove_autostart(args: &Value) -> Result<String> {
    let wanted = args["entry"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let found: Vec<PathBuf> = autostart_entries()
        .into_iter()
        .filter(|p| {
            !wanted.is_empty()
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().to_lowercase().contains(&wanted))
        })
        .collect();
    let [path] = found.as_slice() else {
        return Err(Fault::failed(format!(
            "say which entry. {}",
            list_autostart()
        )));
    };
    host::checked(&["gio", "trash", "--", &path.to_string_lossy()], 20).await?;
    Ok(format!(
        "{} no longer starts at login (its entry is in the trash).",
        path.file_stem().unwrap_or_default().to_string_lossy()
    ))
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "default_applications" => default_applications(args).await,
        "set_default_application" => set_default_application(args).await,
        "list_autostart" => api::blocking(|| Ok(list_autostart())).await,
        "add_autostart" => add_autostart(args).await,
        "remove_autostart" => remove_autostart(args).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_map_to_mime_types() {
        assert_eq!(mime_types(" PDF ").unwrap(), ["application/pdf"]);
        assert_eq!(mime_types("text/markdown").unwrap(), ["text/markdown"]);
        assert_eq!(
            mime_types("terminal").unwrap_err().message,
            "'kind' must be one of browser, email, pdf, images, music, video, text, folders, \
             or a MIME type like text/markdown"
        );
    }
}
