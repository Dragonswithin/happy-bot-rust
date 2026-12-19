//! The desktop wallpaper: reading it, setting it (one picture, a package or a
//! slideshow), undoing a change, the `wallpaper_choices` picker and
//! `POST /wallpapers/set` (reference `tools/appearance.py`,
//! `wallpaper_routes.py` and `tools/undo.py`).
//!
//! Plasma is asked the way its own settings pages do: a picture or package
//! goes through `plasma-apply-wallpaperimage`; a slideshow and the read-back
//! go through the Plasma shell's `evaluateScript` called with `qdbus6`. A
//! picture change is read back and refused when the desktop still shows
//! something else. The wallpaper shown before a change is recorded in the
//! undo journal as kind `wallpaper`, and `undo` puts it back.
//!
//! `POST /wallpapers/set` accepts only a `target` that `catalog::choices`
//! lists now, runs only while the system tools are switched on, and writes the
//! action log, so a click can do no more than the picker shows. Unlike the
//! reference, a picture or folder inside Happy Bot's private stores is
//! refused. Changes are serialized; each external program is bounded by a
//! timeout and runs without a shell.
mod catalog;

use super::{
    Session,
    api::{Fault, Input, Result},
    permissions, platform, process, store, tools, undo,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tokio::sync::Mutex;

const SLIDESHOW: &str = "org.kde.slideshow";
const CARD_LIMIT: usize = 48;
const IMAGE_EXTENSIONS: [&str; 12] = [
    "jpg", "jpeg", "png", "webp", "bmp", "gif", "svg", "avif", "jxl", "heic", "tif", "tiff",
];
const READ_SCRIPT: &str = r#"var d = desktops()[0]; var p = d.wallpaperPlugin; d.currentConfigGroup = ["Wallpaper", p, "General"]; print(JSON.stringify({plugin: p, image: String(d.readConfig("Image") || ""), folders: String(d.readConfig("SlidePaths") || ""), interval: String(d.readConfig("SlideInterval") || "")}));"#;
static CHANGES: Mutex<()> = Mutex::const_new(());

fn failure(message: impl Into<String>) -> Fault {
    Fault::invalid(message)
}
/// Run a Plasma shell script; what it printed, or "" when unreachable.
async fn evaluate(script: &str) -> String {
    let Ok(mut cmd) = process::command("qdbus6") else {
        return String::new();
    };
    cmd.args([
        "org.kde.plasmashell",
        "/PlasmaShell",
        "org.kde.PlasmaShell.evaluateScript",
        script,
    ]);
    match process::run(&mut cmd, &[], 256 * 1024, 10).await {
        Ok(out) if out.success => String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        _ => String::new(),
    }
}
fn is_package(path: &Path) -> bool {
    path.join("metadata.json").is_file() && path.join("contents/images").is_dir()
}
/// The first desktop's wallpaper: `{"image"}`, `{"slideshow","interval"}`
/// or `{}` when it cannot be read or is another kind.
pub(super) async fn current() -> Value {
    let state: Value = serde_json::from_str(&evaluate(READ_SCRIPT).await).unwrap_or_default();
    if state["plugin"] == SLIDESHOW {
        let folders: Vec<&str> = state["folders"]
            .as_str()
            .unwrap_or_default()
            .split(',')
            .filter(|f| !f.is_empty())
            .collect();
        let interval = state["interval"]
            .as_str()
            .and_then(|i| i.parse::<u64>().ok());
        return if folders.is_empty() {
            json!({})
        } else {
            json!({"slideshow":folders,"interval":interval})
        };
    }
    let raw = state["image"].as_str().unwrap_or_default();
    let image = raw
        .strip_prefix("file://")
        .unwrap_or(raw)
        .trim_end_matches('/');
    let path = Path::new(image);
    if state["plugin"] == "org.kde.image"
        && !image.is_empty()
        && (path.is_file() || is_package(path))
    {
        json!({"image":image})
    } else {
        json!({})
    }
}
fn has_images(dir: &Path, depth: u8) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            let path = e.path();
            if path.is_dir() {
                depth < 16 && !path.is_symlink() && has_images(&path, depth + 1)
            } else {
                path.extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|x| IMAGE_EXTENSIONS.contains(&x.to_lowercase().as_str()))
            }
        })
}
async fn apply_slideshow(folders: &[String], interval: Option<u64>) -> Result<()> {
    let joined = serde_json::to_string(&folders.join(",")).unwrap_or_default();
    let plugin = serde_json::to_string(SLIDESHOW).unwrap_or_default();
    let every = interval.map_or("null".into(), |i| i.to_string());
    let script = format!(
        "var folders = {joined}; var interval = {every}; var shown = [];\ndesktops().forEach(function (d) {{\n  d.wallpaperPlugin = {plugin};\n  d.currentConfigGroup = ['Wallpaper', {plugin}, 'General'];\n  d.writeConfig('SlidePaths', folders);\n  if (interval) d.writeConfig('SlideInterval', interval);\n  d.reloadConfig();\n  shown.push(d.wallpaperPlugin);\n}});\nprint(shown.join(','));"
    );
    let shown = evaluate(&script).await;
    if shown.is_empty() || shown.split(',').any(|p| p != SLIDESHOW) {
        return Err(failure(if shown.is_empty() {
            "the desktop did not switch to the slideshow (the Plasma shell did not answer)"
                .to_owned()
        } else {
            format!("the desktop did not switch to the slideshow (it shows {shown})")
        }));
    }
    Ok(())
}
async fn run_checked(program: &str, arg: &str) -> Result<()> {
    let mut cmd = process::command(program)
        .map_err(|_| failure(format!("the '{program}' command is not installed")))?;
    cmd.arg(arg);
    let out = process::run(&mut cmd, &[], 64 * 1024, 20).await?;
    if !out.success {
        let said = String::from_utf8_lossy(if out.stderr.is_empty() {
            &out.stdout
        } else {
            &out.stderr
        })
        .trim()
        .chars()
        .take(300)
        .collect::<String>();
        return Err(failure(if said.is_empty() {
            format!("{program} failed")
        } else {
            said
        }));
    }
    Ok(())
}
fn absolute(raw: &str) -> PathBuf {
    let path = if let Some(rest) = raw.strip_prefix("~/") {
        platform::home().join(rest)
    } else if raw.starts_with('/') {
        PathBuf::from(raw)
    } else {
        platform::home().join(raw)
    };
    PathBuf::from(path.to_string_lossy().trim_end_matches('/'))
}
fn private(path: &Path) -> bool {
    let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    platform::files::private_roots()
        .iter()
        .any(|root| real.starts_with(root) || path.starts_with(root))
}
/// `set_wallpaper`: one picture or package (`image`), or a slideshow of a
/// folder (`folder`, `interval_minutes`). Records the previous wallpaper.
pub(super) async fn set(args: &Value) -> Result<String> {
    let image = args["image"].as_str().unwrap_or_default().trim();
    let folder = args["folder"].as_str().unwrap_or_default().trim();
    if image.is_empty() == folder.is_empty() {
        return Err(failure(
            "give either 'image' (one picture) or 'folder' (a slideshow of its pictures)",
        ));
    }
    let _guard = CHANGES.lock().await;
    let previous = current().await;
    let done = if !folder.is_empty() {
        let dir = absolute(folder);
        let shown = dir.display().to_string();
        if !dir.is_dir() {
            return Err(failure(format!("{shown} is not a folder that exists")));
        }
        if private(&dir) {
            return Err(Fault::denied("That path contains private or special data."));
        }
        let scan = dir.clone();
        if !tokio::task::spawn_blocking(move || has_images(&scan, 0))
            .await
            .unwrap_or(false)
        {
            return Err(failure(format!("{shown} has no pictures in it")));
        }
        let minutes = match args.get("interval_minutes") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_f64()
                    .filter(|m| *m > 0. && *m <= 7. * 24. * 60.)
                    .ok_or_else(|| {
                        failure("'interval_minutes' must be a number of minutes, at most a week")
                    })?,
            ),
        };
        apply_slideshow(
            std::slice::from_ref(&shown),
            minutes.map(|m| (m * 60.).round() as u64),
        )
        .await?;
        match minutes {
            Some(m) => format!(
                "Wallpaper is now a slideshow of the pictures in {shown}, changing every {m} minutes."
            ),
            None => format!("Wallpaper is now a slideshow of the pictures in {shown}."),
        }
    } else {
        let path = absolute(image);
        let shown = path.display().to_string();
        if !(path.is_file() || is_package(&path)) {
            return Err(failure(format!(
                "{shown} is not an image file or wallpaper package that exists"
            )));
        }
        if private(&path) {
            return Err(Fault::denied("That path contains private or special data."));
        }
        run_checked("plasma-apply-wallpaperimage", &shown).await?;
        if let Some(now) = current().await["image"].as_str()
            && !catalog::same(now, &shown)
        {
            return Err(failure(format!("the desktop still does not show {shown}")));
        }
        format!("Wallpaper set to {shown}.")
    };
    if previous.as_object().is_some_and(|m| !m.is_empty()) {
        undo::record("wallpaper", "Changed the wallpaper", previous)?;
    }
    Ok(done)
}
/// Set one picture as the wallpaper (the picture card's "Set as wallpaper").
pub(super) async fn apply_image(path: &str) -> Result<String> {
    set(&json!({"image":path})).await
}
/// Put back the wallpaper an undo entry recorded.
pub(super) async fn undo(data: &Value) -> Result<String> {
    let _guard = CHANGES.lock().await;
    if let Some(folders) = data["slideshow"].as_array().filter(|f| !f.is_empty()) {
        let folders: Vec<String> = folders
            .iter()
            .filter_map(|f| f.as_str().map(str::to_owned))
            .collect();
        apply_slideshow(&folders, data["interval"].as_u64()).await?;
    } else {
        let image = data["image"]
            .as_str()
            .filter(|i| i.starts_with('/'))
            .ok_or_else(|| failure("That change cannot be undone here."))?;
        run_checked("plasma-apply-wallpaperimage", image).await?;
    }
    Ok("Put the previous wallpaper back.".into())
}
fn choice_id(target: &str) -> String {
    store::hash(target.as_bytes())[..10].to_owned()
}
/// `wallpaper_choices`: the result text and the picker card.
pub(super) async fn choices(s: &Session, args: &Value) -> Result<(String, Option<Value>)> {
    let words: Vec<String> = args["query"]
        .as_str()
        .unwrap_or_default()
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let shown = current().await["image"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let overrides = s.settings().value.folders.clone();
    let found: Vec<Value> =
        tokio::task::spawn_blocking(move || catalog::choices(&overrides, &shown))
            .await
            .map_err(|_| store::storage())?
            .into_iter()
            .filter(|i| {
                let name = i["name"].as_str().unwrap_or_default().to_lowercase();
                words.iter().all(|w| name.contains(w.as_str()))
            })
            .collect();
    if found.is_empty() {
        let lead = if words.is_empty() {
            "No wallpapers were found on this computer."
        } else {
            "No wallpaper on this computer matches that."
        };
        return Ok((
            format!(
                "{lead} KDE's Wallpaper settings page (open_settings_page kcm_wallpaper) can download more."
            ),
            None,
        ));
    }
    let listed: Vec<Value> = found.iter().take(CARD_LIMIT).cloned().collect();
    let rows: Vec<Value> = listed
        .iter()
        .map(|i| {
            let mut row =
                json!({"id":choice_id(i["target"].as_str().unwrap_or_default()),"name":i["name"]});
            if i["current"] == true {
                row["current"] = true.into();
            }
            row
        })
        .collect();
    let text = json!({"wallpapers":rows,"more":found.len() - listed.len(),
        "note":"The user sees these as thumbnails under your answer and sets one with a click; the card also opens KDE's Wallpaper settings. Do not list them or their paths."});
    Ok((
        text.to_string(),
        Some(json!({"kind":"wallpapers","wallpapers":listed})),
    ))
}
/// `POST /wallpapers/set`: a click in the wallpaper picker card.
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    let target = r.body["target"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let overrides = s.settings().value.folders.clone();
    let check = target.clone();
    let listed = !target.is_empty()
        && tokio::task::spawn_blocking(move || catalog::allowed(&overrides, &check))
            .await
            .unwrap_or(false);
    if !listed {
        return Err(failure(
            "That is not one of the wallpapers on this computer.",
        ));
    }
    if !tools::enabled(&s.settings().value, "set_wallpaper") {
        return Err(failure(
            "Changing the wallpaper is switched off in Happy Bot's settings.",
        ));
    }
    let args = json!({"image":target});
    let result = set(&args).await;
    let outcome = if result.is_ok() {
        "ran from the wallpaper picker"
    } else {
        "failed from the wallpaper picker"
    };
    let _ = permissions::audit(
        &json!({"name":"set_wallpaper","arguments":args}),
        "change",
        outcome,
    );
    let message = result.map_err(|e| failure(e.message))?;
    Ok(json!({"ok":true,"message":message}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_and_ids_are_stable() {
        assert_eq!(choice_id("/usr/share/wallpapers/Next").len(), 10);
        assert_eq!(choice_id("a"), choice_id("a"));
        assert!(absolute("/srv/pics/").ends_with("pics"));
        assert!(absolute("~/x.png").starts_with(platform::home()));
    }
}
