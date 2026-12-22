//! Help screenshots and explicit desktop captures: `POST /context/screenshot`,
//! `POST /context/screenshot/edit` and `POST /screenshot`.
//!
//! Nothing is captured when Happy Bot opens. A window is captured only after
//! the user chose "Help with …", and only when the user's `agent.app_context`
//! setting is not off. Spectacle can capture only the active window, so the
//! target is activated through `kwin` first and captured only once KWin
//! reports that very window as active; the picture can never show Happy Bot
//! or another application. Captures are private (0600) PNGs named by a random
//! 32-hex ID in `screenshots/` under the runtime directory; ones older than a
//! day are pruned whenever another is taken. Clients refer to a preview only
//! by that ID (`preview_path`), never by a path, and hard-linked or special
//! files are refused, so a request cannot read or edit other files.
//!
//! Older clients ask for a capture by window ID without a preview; it is kept
//! in memory (`PENDING`) until the next request about that window takes it.
//! `models`/`text_models` say which configured AIs may see the picture or the
//! window's details, in the user's order (`context_models`).
//!
//! One async lock serializes captures and edits. Spectacle runs through
//! `process` with a deadline. Missing Spectacle or KWin yields `taken: false`
//! with a reason rather than an error. Edits decode and re-encode with `png`
//! on a blocking worker and always write a new file.
use super::{
    Session,
    api::{self, Fault, Input, Result},
    kwin, platform, png, process, store,
};
use happy_bot_core::schema::{Config, ContextPolicy};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::Write,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime},
};

const KEEP: Duration = Duration::from_secs(24 * 3600);
static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static PENDING: Mutex<BTreeMap<String, PathBuf>> = Mutex::new(BTreeMap::new());

fn folder() -> PathBuf {
    platform::runtime_root().join("screenshots")
}
/// Whether a model is given the note about the user's application.
pub(super) fn shows_context(policy: ContextPolicy, local: bool) -> bool {
    policy == ContextPolicy::Any || policy == ContextPolicy::Local && local
}
/// Models in the user's order allowed to see Help text or, with `vision`, screenshots.
pub(super) fn context_models(c: &Config, vision: bool) -> Vec<String> {
    let names = c.model_order.iter().flatten().map(String::as_str).collect();
    let need = happy_bot_core::Need {
        vision,
        ..Default::default()
    };
    c.rank(names, need)
        .into_iter()
        .filter(|name| {
            let m = &c.models[*name];
            let local = m.private();
            (!vision || m.vision)
                && shows_context(c.agent.app_context, local)
                && (local || !c.agent.local_only)
        })
        .map(str::to_owned)
        .collect()
}
pub(super) fn wanted(c: &Config) -> bool {
    !context_models(c, true).is_empty()
}
/// Resolve a daemon-generated capture ID, never a client-supplied path.
pub(super) fn preview_path(id: &str) -> Option<PathBuf> {
    if id.len() != 32 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let path = folder().join(format!("{id}.png"));
    let meta = path.symlink_metadata().ok()?;
    (meta.is_file() && meta.nlink() == 1).then_some(path)
}
fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let cutoff = SystemTime::now() - KEEP;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "png")
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t < cutoff)
        {
            let _ = std::fs::remove_file(path);
        }
    }
}
/// Save a private, uniquely named Spectacle capture; `None` when none was taken.
async fn capture_png(options: &[&str]) -> Option<PathBuf> {
    let dir = folder();
    store::mkdir(&dir).ok()?;
    prune(&dir);
    let target = dir.join(format!("{}.png", store::random_id().ok()?));
    let mut cmd = process::command("spectacle").ok()?;
    let out = process::run(
        cmd.args(["-b", "-n"]).args(options).arg("-o").arg(&target),
        &[],
        64 * 1024,
        10,
    )
    .await;
    let taken = out.is_ok_and(|o| o.success)
        && target
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() > 0);
    if taken && std::fs::set_permissions(&target, PermissionsExt::from_mode(0o600)).is_ok() {
        return Some(target);
    }
    let _ = std::fs::remove_file(&target);
    None
}
/// A screenshot of one window, made active first; `None` unless KWin
/// confirms that window is active.
async fn capture_window(window: &str) -> Option<PathBuf> {
    if window.is_empty() || process::command("spectacle").is_err() {
        return None;
    }
    let _ = kwin::focus_window(window).await;
    let mut active = false;
    for _ in 0..10 {
        if kwin::active_window_id().await == window {
            active = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if !active {
        return None;
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    // The compositor's shadow can add a wide transparent border.
    capture_png(&["-a", "--no-shadow"]).await
}
fn file_url(path: &Path) -> String {
    url::Url::from_file_path(path).map_or_else(|()| String::new(), String::from)
}
fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}
/// The screenshot an older client asked for, once; for the next request.
pub(super) fn take_pending(window: &str) -> Option<PathBuf> {
    PENDING.lock().ok()?.remove(window)
}
async fn capture(s: &Session, r: &Input) -> Result {
    let config = s.settings().value.clone();
    if config.agent.app_context == ContextPolicy::Off {
        return Ok(json!({"ok":true,"taken":false,"reason":"disabled"}));
    }
    let window = match &r.body["window"] {
        Value::String(v) => v.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    let _guard = LOCK.lock().await;
    if r.body["preview"] == true {
        let path = if r.body["desktop"] == true && window.is_empty() {
            // Give the compositor time to draw the desktop without the Help popup.
            capture_png(&["-f", "-d", "350"]).await
        } else {
            capture_window(&window).await
        };
        let Some(path) = path else {
            let reason = if process::command("spectacle").is_ok() {
                "capture_failed"
            } else {
                "missing_spectacle"
            };
            return Ok(json!({"ok":true,"taken":false,"reason":reason}));
        };
        let vision: Vec<&String> = config
            .models
            .iter()
            .filter(|(_, m)| m.vision)
            .map(|(n, _)| n)
            .collect();
        return Ok(json!({
            "ok": true, "taken": true, "url": file_url(&path), "id": stem(&path),
            "models": context_models(&config, true),
            "text_models": context_models(&config, false),
            "vision_models": vision,
        }));
    }
    if window.is_empty() || !wanted(&config) {
        return Ok(json!({"ok":true,"taken":false}));
    }
    let path = capture_window(&window).await;
    if let Some(p) = &path
        && let Ok(mut pending) = PENDING.lock()
    {
        pending.insert(window, p.clone());
    }
    Ok(json!({"ok":true,"taken":path.is_some()}))
}
fn coordinates(body: &Value, count: usize) -> Option<Vec<f64>> {
    let list = body["coordinates"].as_array()?;
    (list.len() == count)
        .then(|| list.iter().map(Value::as_f64).collect::<Option<Vec<_>>>())
        .flatten()
        .filter(|v| v.iter().all(|n| (0.0..=1.0).contains(n)))
}
/// Mark a point or keep a rectangle; coordinates are fractions of the image.
fn edit(path: &Path, action: &str, body: &Value) -> Result<PathBuf> {
    let count = match action {
        "point" => 2,
        "crop" => 4,
        _ => 0,
    };
    let c = (count > 0)
        .then(|| coordinates(body, count))
        .flatten()
        .ok_or_else(|| Fault::invalid("Select a point or area inside the screenshot."))?;
    let failed = || {
        Fault::new(
            "edit_failed",
            "The screenshot could not be edited. Try taking it again.",
        )
    };
    let bytes = store::bytes(path, 256 * 1024 * 1024)
        .ok()
        .flatten()
        .ok_or_else(failed)?;
    let image = png::decode(&bytes).ok_or_else(failed)?;
    let (w, h) = (f64::from(image.width), f64::from(image.height));
    let result = if action == "crop" {
        if c[2] <= c[0] || c[3] <= c[1] {
            return Err(Fault::invalid("Drag across the area you want to keep."));
        }
        png::crop(
            &image,
            (c[0] * w).floor() as u32,
            (c[1] * h).floor() as u32,
            (c[2] * w).ceil() as u32,
            (c[3] * h).ceil() as u32,
        )
    } else {
        let mut rgb = png::opaque(image);
        let (cx, cy) = (
            (c[0] * (w - 1.)).round() as i64,
            (c[1] * (h - 1.)).round() as i64,
        );
        let radius = ((w.min(h) * 0.045).round() as i64).max(6);
        let stroke = (radius / 7).max(2);
        for (size, color) in [
            (radius + stroke, [255, 255, 255]),
            (radius, [0xd1, 0x2c, 0x42]),
        ] {
            png::ring(&mut rgb, cx, cy, size, stroke, color);
        }
        rgb
    };
    let target = path.with_file_name(format!("{}.png", store::random_id()?));
    let encoded = png::encode(&result);
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&target)
        .and_then(|mut f| f.write_all(&encoded))
        .map_err(|_| {
            let _ = std::fs::remove_file(&target);
            failed()
        })?;
    Ok(target)
}
/// A full-desktop screenshot for `happy-bot screenshot`.
async fn desktop() -> Value {
    if process::command("spectacle").is_err() {
        return json!({"ok":false,"error":"spectacle is not installed"});
    }
    let dir = folder();
    if store::mkdir(&dir).is_err() {
        return json!({"ok":false,"error":"the screenshot folder could not be created"});
    }
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let target = dir.join(format!("desktop-context-{stamp}.png"));
    let mut cmd = process::command("spectacle").expect("checked above");
    match process::run(
        cmd.args(["-b", "-n", "-o"]).arg(&target),
        &[],
        64 * 1024,
        30,
    )
    .await
    {
        Ok(out) if out.success => json!({"ok":true,"path":target}),
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            json!({"ok":false,"error":if err.is_empty(){"spectacle failed".into()}else{err}})
        }
        Err(e) => json!({"ok":false,"error":e.message}),
    }
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    match r.path.as_str() {
        "/context/screenshot" => capture(s, r).await,
        "/screenshot" => {
            let _guard = LOCK.lock().await;
            Ok(desktop().await)
        }
        _ => {
            if s.settings().value.agent.app_context == ContextPolicy::Off {
                return Err(Fault::new(
                    "disabled",
                    "Help screenshots are turned off in Behaviour settings.",
                ));
            }
            let path = preview_path(r.arg("id")).ok_or_else(|| {
                Fault::missing("This screenshot is no longer available. Take it again.")
            })?;
            let action = r.arg("action").to_owned();
            let body = r.body.clone();
            let _guard = LOCK.lock().await;
            let edited = api::blocking(move || edit(&path, &action, &body)).await?;
            Ok(json!({"ok":true,"id":stem(&edited),"url":file_url(&edited)}))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_generated_ids_resolve() {
        for bad in ["../x", "ABCDEF0123456789abcdef0123456789", "abc", ""] {
            assert!(preview_path(bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn edits_validate_and_write_new_private_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.png");
        let image = png::Image {
            width: 40,
            height: 20,
            channels: 4,
            pixels: vec![9; 40 * 20 * 4],
        };
        std::fs::write(&source, png::encode(&image)).unwrap();
        let bad = edit(&source, "crop", &json!({"coordinates":[0.5,0.5,0.2,0.9]})).unwrap_err();
        assert_eq!(bad.message, "Drag across the area you want to keep.");
        for body in [
            json!({"coordinates":[0.1,true]}),
            json!({"coordinates":[2,0]}),
            json!({}),
        ] {
            assert_eq!(edit(&source, "point", &body).unwrap_err().code, "invalid");
        }
        let cropped = edit(&source, "crop", &json!({"coordinates":[0.25,0,0.75,0.5]})).unwrap();
        let out = png::decode(&std::fs::read(&cropped).unwrap()).unwrap();
        assert_eq!((out.width, out.height, out.channels), (20, 10, 4));
        assert_eq!(cropped.metadata().unwrap().mode() & 0o777, 0o600);
        let marked = edit(&source, "point", &json!({"coordinates":[0.5,0.5]})).unwrap();
        let out = png::decode(&std::fs::read(marked).unwrap()).unwrap();
        assert_eq!(out.channels, 3);
        assert!(out.pixels.chunks(3).any(|p| p == [0xd1, 0x2c, 0x42]));
    }
}
