//! KDE settings and System Settings pages, ported from Happy Bot KDE
//! `tools/desktop_settings.py` and `tools/system.py`.
//!
//! `find_desktop_setting` searches KDE's own schemas (`schemas`) and KWin's
//! desktop effects, reports each match's current value and the System
//! Settings pages (`kcmshell6 --list`, read once per process) whose words
//! match. `change_desktop_setting` accepts only a setting found that way,
//! checks the value against its schema, writes it with
//! `kwriteconfig6 --notify`, reads it back and then asks KWin or the screen
//! locker to reload where the reference does. `write_kde_setting` covers
//! keys outside the schemas and also reads its value back. Both record the
//! previous value as undo kind `kde_setting`; `restore` writes it again or
//! deletes a key that was unset.
//!
//! Every file name passes `settings_file`, which keeps writes inside the
//! user's configuration folder (outside Happy Bot's private settings), as
//! the reference's `checked_kde_file` does. `open_settings_page` starts
//! System Settings through `actions::launch`.
//!
//! `file_index_off` tells the setup check (`doctor`) whether KDE's file
//! indexer is switched off. It only reads.
use super::{Fault, Result, Value, checked, launch, probe, schemas, text};
use crate::session::{actions, bus, platform, undo};
use std::path::{Component, Path, PathBuf};
use tokio::sync::OnceCell;

pub(super) const NAMES: &[&str] = &[
    "find_desktop_setting",
    "change_desktop_setting",
    "open_settings_page",
    "write_kde_setting",
];
/// What kreadconfig6 prints for an unset key. No real setting holds it.
const UNSET: &str = "__happy_bot_unset_5c1e__";
const NEXT_LOGIN: &[&str] = &[
    "ksmserverrc",
    "plasma-localerc",
    "ksplashrc",
    "kxkbrc",
    "kaccessrc",
];
const EFFECT_ENDINGS: &[&str] = &[
    "windows", "window", "desktop", "popups", "screen", "cursor", "changes", "clicker", "lamp",
];

/// A KDE setting's current value, or `None` when unset or unreadable.
pub(super) async fn read(file: &str, group: &str, key: &str) -> Option<String> {
    let out = probe(
        "kreadconfig6",
        &[
            "--file",
            file,
            "--group",
            group,
            "--key",
            key,
            "--default",
            UNSET,
        ],
        5,
    )
    .await?;
    let value = out.strip_suffix('\n').unwrap_or(&out).to_owned();
    (value != UNSET).then_some(value)
}
/// Whether KDE's file indexer is switched off, by the user or by the
/// distribution's defaults, which `kreadconfig6` includes. KDE indexes unless
/// told not to, so an unset or unreadable setting counts as on. The words are
/// the ones KConfig takes for false.
pub(in crate::session) async fn file_index_off() -> bool {
    read("baloofilerc", "Basic Settings", "Indexing-Enabled")
        .await
        .is_some_and(|v| {
            ["false", "no", "off", "0"]
                .iter()
                .any(|word| v.trim().eq_ignore_ascii_case(word))
        })
}
/// The reference's `checked_kde_file`: a file in the user's configuration
/// folder, never elsewhere and never Happy Bot's own settings.
pub(super) fn settings_file(value: &str) -> Result<()> {
    let config = platform::config_root();
    let Some(path) = within(&config, &platform::home(), value) else {
        return Err(Fault::denied(format!(
            "{value} is not a settings file in {}. Give a file name such as kwinrc.",
            config.display()
        )));
    };
    if platform::files::private_roots()
        .iter()
        .any(|r| path.starts_with(r) || resolve(&path).starts_with(r))
    {
        return Err(Fault::denied("Happy Bot keeps this location private."));
    }
    Ok(())
}
/// The path `value` names when it stays inside `config` after following links.
fn within(config: &Path, home: &Path, value: &str) -> Option<PathBuf> {
    let raw = match value.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(value),
    };
    if value.is_empty()
        || value.chars().any(char::is_control)
        || raw.components().any(|c| c == Component::ParentDir)
    {
        return None;
    }
    let path = if raw.is_absolute() {
        raw
    } else {
        config.join(raw)
    };
    let (base, resolved) = (resolve(config), resolve(&path));
    (resolved.starts_with(&base) && resolved != base).then_some(path)
}
/// Follow links in the existing part of `path`, keeping the missing rest.
fn resolve(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if let Ok(real) = ancestor.canonicalize() {
            return real.join(path.strip_prefix(ancestor).unwrap_or(Path::new("")));
        }
    }
    path.to_owned()
}

async fn kwin_property(name: &str) -> Vec<String> {
    let Ok(proxy) = bus::running(
        "org.kde.KWin",
        "/Effects",
        "org.freedesktop.DBus.Properties",
    )
    .await
    else {
        return vec![];
    };
    let reply: zbus::Result<zbus::zvariant::OwnedValue> =
        proxy.call("Get", &("org.kde.kwin.Effects", name)).await;
    reply
        .ok()
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .unwrap_or_default()
}
fn effect_words(name: &str) -> std::collections::BTreeSet<String> {
    let lower = name.to_lowercase();
    let mut words: std::collections::BTreeSet<String> = [
        lower.clone(),
        "effect".into(),
        "effects".into(),
        "animation".into(),
    ]
    .into();
    for ending in EFFECT_ENDINGS {
        if lower.len() > ending.len()
            && let Some(start) = lower.strip_suffix(ending)
        {
            words.insert(start.into());
            words.insert((*ending).into());
        }
    }
    words
}
/// KWin's desktop effects as switchable settings (`kwinrc [Plugins] <name>Enabled`).
async fn effects() -> Vec<schemas::Setting> {
    kwin_property("listOfEffects")
        .await
        .into_iter()
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .map(|n| schemas::Setting {
            file: "kwinrc".into(),
            group: "Plugins".into(),
            key: format!("{n}Enabled"),
            kind: "Bool".into(),
            label: format!("{n} desktop effect"),
            schema: "KWin effects".into(),
            words: effect_words(&n),
            ..Default::default()
        })
        .collect()
}
/// System Settings pages as `(id, description)`.
async fn pages() -> &'static [(String, String)] {
    static PAGES: OnceCell<Vec<(String, String)>> = OnceCell::const_new();
    PAGES
        .get_or_init(|| async {
            probe("kcmshell6", &["--list"], 15)
                .await
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let (id, rest) = l.trim().split_once(char::is_whitespace)?;
                    let description = rest.trim_start().strip_prefix('-')?;
                    (id.starts_with("kcm_") && description.starts_with(char::is_whitespace))
                        .then(|| (id.to_owned(), description.trim().to_owned()))
                })
                .collect()
        })
        .await
}
fn singular(word: &str) -> String {
    match word.strip_suffix('s') {
        Some(stem) if word.len() > 3 => stem.into(),
        _ => word.into(),
    }
}
fn matching_pages<'a>(
    all: &'a [(String, String)],
    words: &str,
    limit: usize,
) -> Vec<&'a (String, String)> {
    let wanted: std::collections::BTreeSet<String> =
        schemas::words(words).iter().map(|w| singular(w)).collect();
    let mut scored: Vec<(usize, &(String, String))> = all
        .iter()
        .filter_map(|page| {
            let (id, description) = page;
            let mut text: std::collections::BTreeSet<String> = schemas::words(&format!(
                "{} {description}",
                id.strip_prefix("kcm_").unwrap_or(id)
            ))
            .into_iter()
            .collect();
            let extra: Vec<String> = text
                .iter()
                .filter(|w| w.ends_with('s') && w.len() > 3)
                .map(|w| w[..w.len() - 1].to_owned())
                .collect();
            text.extend(extra);
            let hits = wanted.intersection(&text).count();
            (hits > 0).then_some((hits, page))
        })
        .collect();
    scored.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.cmp(y)));
    scored.into_iter().take(limit).map(|(_, p)| p).collect()
}
async fn find(args: &Value) -> Result<String> {
    let words = args["words"].as_str().unwrap_or_default().trim();
    if words.is_empty() {
        return Err(Fault::invalid(
            "Say what the setting is about, such as \"animation speed\".",
        ));
    }
    let extra = effects().await;
    let all: Vec<&schemas::Setting> = schemas::settings().iter().chain(&extra).collect();
    let mut lines = vec![];
    let mut loaded: Option<Vec<String>> = None;
    for setting in schemas::search(words, 10, &all) {
        let mut current = read(&setting.file, &setting.group, &setting.key).await;
        if setting.schema == "KWin effects" {
            if loaded.is_none() {
                loaded = Some(kwin_property("loadedEffects").await)
            }
            let name = setting.key.strip_suffix("Enabled").unwrap_or(&setting.key);
            let on = loaded.as_ref().is_some_and(|l| l.iter().any(|v| v == name));
            current = Some(if on { "on" } else { "off" }.into())
        }
        lines.push(format!(
            "- {}. Now: {}",
            setting.describe(),
            current.as_deref().unwrap_or("the default")
        ))
    }
    let found = matching_pages(pages().await, words, 4);
    if !found.is_empty() {
        lines.push(format!(
            "System Settings pages: {}",
            found
                .iter()
                .map(|(id, d)| format!("{id} ({d})"))
                .collect::<Vec<_>>()
                .join("; ")
        ))
    }
    Ok(if lines.is_empty() {
        format!("No KDE setting or System Settings page matches '{words}'.")
    } else {
        lines.join("\n")
    })
}
fn quoted(v: &Option<String>) -> String {
    v.as_ref()
        .map_or_else(|| "nothing".into(), |s| format!("'{s}'"))
}
fn record(file: &str, group: &str, key: &str, previous: &Option<String>) -> &'static str {
    let saved = undo::record(
        "kde_setting",
        &format!("Set [{group}] {key} in {file}"),
        serde_json::json!({"file":file,"group":group,"key":key,"previous":previous}),
    );
    if saved.is_err() {
        " Undo could not be saved."
    } else {
        ""
    }
}
async fn reload(file: &str) {
    let (service, path, interface, method) = match file {
        "kwinrc" | "breezerc" => ("org.kde.KWin", "/KWin", "org.kde.KWin", "reconfigure"),
        "kscreenlockerrc" => (
            "org.freedesktop.ScreenSaver",
            "/ScreenSaver",
            "org.kde.screensaver",
            "configure",
        ),
        _ => return,
    };
    if let Ok(proxy) = bus::running(service, path, interface).await {
        let _ = proxy.call::<_, _, ()>(method, &()).await;
    }
}
async fn change(args: &Value) -> Result<String> {
    let [file, group, key] =
        ["file", "group", "key"].map(|k| args[k].as_str().unwrap_or_default().trim());
    let extra;
    let setting = match schemas::find(file, group, key) {
        Some(s) => s,
        None => {
            extra = effects().await;
            extra
                .iter()
                .find(|s| s.file == file && s.group == group && s.key == key)
                .ok_or_else(|| {
                    Fault::invalid(format!(
                        "{file} [{group}] {key} is not a setting KDE describes; find it with find_desktop_setting first."
                    ))
                })?
        }
    };
    let value = schemas::checked_value(setting, &args["value"])
        .map_err(|e| Fault::invalid(format!("{e}.")))?;
    settings_file(file)?;
    let previous = read(file, group, key).await;
    let mut command = vec!["--notify", "--file", file, "--group", group, "--key", key];
    if setting.kind == "Bool" {
        command.extend(["--type", "bool"])
    }
    command.push(&value);
    let ran = launch("kwriteconfig6", &command, &[], 10).await?;
    if !ran.ok {
        let said = if ran.stderr.trim().is_empty() {
            &ran.stdout
        } else {
            &ran.stderr
        };
        return Err(Fault::failed(format!(
            "kwriteconfig6 failed: {}",
            said.trim().chars().take(200).collect::<String>()
        )));
    }
    let note = record(file, group, key, &previous);
    let now = read(file, group, key).await;
    if now.as_deref() != Some(value.as_str()) {
        return Err(Fault::failed(format!(
            "The setting reads {} after writing '{value}'.",
            quoted(&now)
        )));
    }
    reload(file).await;
    let when = if matches!(file, "kwinrc" | "breezerc" | "kscreenlockerrc") {
        "It applies at once."
    } else if NEXT_LOGIN.contains(&file) {
        "It applies the next time the user logs in."
    } else if schemas::APP_FILES.contains(&file) {
        "It applies when that application starts next."
    } else {
        "Plasma and KDE programs that watch it apply it at once; others when they start next."
    };
    Ok(format!(
        "Set {file} [{group}] {key} = {value} (was {}). {when}{note}",
        previous.as_deref().unwrap_or("the default")
    ))
}
async fn open_page(args: &Value) -> Result<String> {
    let wanted = args["page"].as_str().unwrap_or_default().trim();
    let all = pages().await;
    let page = all
        .iter()
        .find(|(id, _)| id == wanted)
        .or_else(|| matching_pages(all, wanted, 1).into_iter().next())
        .ok_or_else(|| Fault::missing(format!("No System Settings page matches '{wanted}'.")))?;
    let program = platform::files::program("systemsettings")
        .or_else(|| platform::files::program("kcmshell6"))
        .ok_or_else(|| Fault::new("unavailable", "System Settings is not installed."))?;
    let mut cmd = std::process::Command::new(program);
    cmd.arg(&page.0);
    actions::launch(cmd).await?;
    Ok(format!(
        "Opened System Settings at {} ({}). The user can change it there, or operate the page with ui_snapshot and ui_press.",
        page.0, page.1
    ))
}
pub(super) fn scalar(v: &Value) -> Option<String> {
    Some(match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    })
}
async fn write(args: &Value) -> Result<String> {
    let (file, group, key) = (
        text(args, "file")?,
        text(args, "group")?,
        text(args, "key")?,
    );
    let value = scalar(&args["value"]).ok_or_else(|| Fault::invalid("'value' is required."))?;
    settings_file(file)?;
    let previous = read(file, group, key).await;
    checked(
        "kwriteconfig6",
        &["--file", file, "--group", group, "--key", key, &value],
        20,
    )
    .await?;
    let note = record(file, group, key, &previous);
    let now = read(file, group, key).await;
    if now.as_deref() != Some(value.as_str()) {
        return Err(Fault::failed(format!(
            "The setting reads {} after writing '{value}'.",
            quoted(&now)
        )));
    }
    Ok(format!(
        "Set [{group}] {key} = {value} in {file}. Some applications apply it only after a restart.{note}"
    ))
}
pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "find_desktop_setting" => find(args).await,
        "change_desktop_setting" => change(args).await,
        "open_settings_page" => open_page(args).await,
        _ => write(args).await,
    }
}
pub(super) async fn restore(data: &Value) -> Result<String> {
    let (file, group, key) = (
        text(data, "file")?,
        text(data, "group")?,
        text(data, "key")?,
    );
    settings_file(file)?;
    let base = ["--file", file, "--group", group, "--key", key];
    let previous = data["previous"].as_str();
    match previous {
        None => {
            checked("kwriteconfig6", &[&base[..], &["--delete"]].concat(), 30).await?;
        }
        Some(v) => {
            checked("kwriteconfig6", &[&base[..], &[v]].concat(), 30).await?;
        }
    }
    if read(file, group, key).await.as_deref() != previous {
        return Err(Fault::failed("The previous setting could not be restored."));
    }
    reload(file).await;
    Ok(match previous {
        None => format!("Removed [{group}] {key} from {file} again."),
        Some(v) => format!("Set [{group}] {key} back to {v}."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pages_and_effect_words() {
        let all = vec![
            (
                "kcm_fonts".to_owned(),
                "Configure user interface fonts".to_owned(),
            ),
            (
                "kcm_powerdevilprofilesconfig".to_owned(),
                "Power management".to_owned(),
            ),
            ("kcm_mouse".to_owned(), "Mouse controls".to_owned()),
        ];
        assert_eq!(matching_pages(&all, "Fonts", 4)[0].0, "kcm_fonts");
        assert_eq!(
            matching_pages(&all, "power management", 1)[0].0,
            "kcm_powerdevilprofilesconfig"
        );
        assert!(matching_pages(&all, "zebra", 4).is_empty());
        let w = effect_words("wobblywindows");
        assert!(w.contains("wobbly") && w.contains("windows") && w.contains("effect"));
        assert_eq!(scalar(&serde_json::json!(true)).unwrap(), "true");
        assert_eq!(scalar(&serde_json::json!(2.5)).unwrap(), "2.5");
        assert_eq!(quoted(&None), "nothing");
        let dir = tempfile::tempdir().unwrap();
        let (config, home) = (dir.path(), Path::new("/home/x"));
        assert!(within(config, home, "kwinrc").is_some());
        assert!(
            within(
                config,
                home,
                &config.join("sub/kdeglobals").to_string_lossy()
            )
            .is_some()
        );
        for bad in ["../.bashrc", "/etc/xdg/kdeglobals", "", "~/.bashrc"] {
            assert!(within(config, home, bad).is_none(), "{bad}");
        }
        assert!(within(config, home, &config.to_string_lossy()).is_none());
        std::os::unix::fs::symlink("/etc", config.join("out")).unwrap();
        assert!(within(config, home, "out/kdeglobals").is_none());
    }
}
