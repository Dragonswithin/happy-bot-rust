//! The pictures Happy Bot made, kept privately until their conversation or
//! picture session expires, ported from the store half of `pictures.py`.
//!
//! Each picture is `<data>/pictures/<id>.<png|jpg|webp>` (0600) with
//! `<id>.json` beside it: `{"id","file","created", prompt, service, model,
//! size, edited, cost, cost_reported}`. The folder is the relocatable
//! `generated` feature store (`platform::locations`), so it may be a trusted
//! symlink. An id is 16 lowercase hex characters and is checked before any
//! path is built, so an id can never name another file. The kind is decided
//! from the bytes; anything that is not PNG, JPEG or WebP is refused.
//!
//! `prune` deletes pictures older than `history_days` that no picture session
//! or saved chat still shows (`sessions::shown_ids`). `save` copies one into
//! the user's Pictures folder (`Happy Bot` inside it), which is theirs to
//! keep, so the copy gets ordinary permissions and is never pruned. All
//! functions block on the file system; callers run them on the blocking pool.
use super::super::{
    api::{Fault, Result},
    platform, store,
};
use happy_bot_platform::{DesktopPlatform, Native};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

// With retention off, only the preview bytes need a path for Qt. Metadata
// and prompts live in memory. The runtime directory is private to the login.
static PREVIEWS: Mutex<BTreeMap<String, Value>> = Mutex::new(BTreeMap::new());
fn previews() -> PathBuf {
    platform::runtime_root().join("picture-previews")
}
pub(super) fn temporary(id: &str) -> bool {
    PREVIEWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(id)
}
pub(super) fn clear_previews() {
    let mut records = PREVIEWS.lock().unwrap_or_else(|e| e.into_inner());
    records.clear();
    let dir = previews();
    if dir.is_symlink() {
        return;
    }
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.file_stem().and_then(|s| s.to_str()).is_some_and(valid)
            && matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("png" | "jpg" | "webp")
            )
            && entry.file_type().is_ok_and(|t| t.is_file())
        {
            let _ = fs::remove_file(path);
        }
    }
    let _ = fs::remove_dir(dir);
}

pub(super) const GONE: &str =
    "That picture is no longer kept (pictures go with their conversation).";

pub(super) fn folder() -> PathBuf {
    platform::data_root().join("pictures")
}
pub(in crate::session) fn valid(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
}
/// The file suffix for picture bytes, or `None` for anything else.
pub(super) fn suffix(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG") {
        Some(".png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some(".jpg")
    } else if data.starts_with(b"RIFF") {
        Some(".webp")
    } else {
        None
    }
}
/// Store a picture just made; returns `{"id","file","created", ...details}`.
pub(in crate::session) fn keep(data: &[u8], details: Value, temporary: bool) -> Result {
    let kind = suffix(data).ok_or_else(|| {
        Fault::invalid("The image service sent something that is not a PNG, JPEG or WebP picture.")
    })?;
    let mut pending = temporary.then(|| PREVIEWS.lock().unwrap_or_else(|e| e.into_inner()));
    let dir = if temporary { previews() } else { folder() };
    if temporary && dir.is_symlink() {
        return Err(store::storage());
    }
    store::mkdir(&dir).map_err(|_| store::storage())?;
    let id = store::random_id()?[..16].to_owned();
    let path = dir.join(format!("{id}{kind}"));
    let mut out = fs::OpenOptions::new()
        .mode(0o600)
        .create_new(true)
        .write(true)
        .open(&path)
        .map_err(|_| store::storage())?;
    if out.write_all(data).and_then(|_| out.sync_all()).is_err() {
        let _ = fs::remove_file(path);
        return Err(store::storage());
    }
    let mut record = json!({"id":id,"file":path,"created":store::now() as u64});
    if let (Some(all), Value::Object(extra)) = (record.as_object_mut(), details) {
        all.extend(extra);
    }
    if let Some(records) = pending.as_mut() {
        records.insert(id, record.clone());
    } else if let Err(e) = store::save(&dir.join(format!("{id}.json")), &record) {
        let _ = fs::remove_file(path);
        return Err(e);
    }
    Ok(record)
}
/// The kept picture `id`: its record with `file`.
pub(super) fn picture(id: &str) -> Result {
    if !valid(id) {
        return Err(Fault::invalid("That is not a picture Happy Bot made."));
    }
    let pending = PREVIEWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .cloned();
    let dir = if pending.is_some() {
        previews()
    } else {
        folder()
    };
    let record = pending
        .or_else(|| {
            store::json(&dir.join(format!("{id}.json")), Value::Null)
                .ok()
                .filter(|r| r["id"] == id)
        })
        .ok_or_else(|| Fault::invalid(GONE))?;
    let file = Path::new(record["file"].as_str().unwrap_or_default());
    if file.parent() != Some(&dir) || !file.is_file() || file.is_symlink() {
        return Err(Fault::invalid(GONE));
    }
    Ok(record)
}
/// Delete one kept picture and its record; saved copies stay.
pub(super) fn delete(id: &str) -> Result<()> {
    if !valid(id) {
        return Err(store::storage());
    }
    let mut records = PREVIEWS.lock().map_err(|_| store::storage())?;
    let dir = if records.contains_key(id) {
        previews()
    } else {
        folder()
    };
    // Remove metadata last so an interrupted deletion can be retried.
    for kind in [".png", ".jpg", ".webp", ".json"] {
        if let Err(e) = fs::remove_file(dir.join(format!("{id}{kind}")))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(store::storage());
        }
    }
    records.remove(id);
    Ok(())
}
/// Delete pictures older than `days` (all of them when 0) except `keep`.
pub(super) fn prune(days: u64, keep: &std::collections::BTreeSet<String>) -> usize {
    let limit = store::now() - days as f64 * 86400.;
    let mut removed = 0;
    for entry in fs::read_dir(folder()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(id) = name.strip_suffix(".json").filter(|id| valid(id)) else {
            continue;
        };
        let old = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .is_some_and(|t| t.as_secs_f64() < limit);
        if !keep.contains(id) && (days == 0 || old) && delete(id).is_ok() {
            removed += 1;
        }
    }
    removed
}
/// The user's Pictures folder with `Happy Bot` inside it.
pub(super) fn pictures_folder(overrides: &BTreeMap<String, String>) -> PathBuf {
    let home = platform::home();
    let found = Native
        .folders(overrides)
        .remove("Pictures")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && *p != home)
        .unwrap_or_else(|| home.join("Pictures"));
    found.join("Happy Bot")
}
/// Copy a kept picture into the Pictures folder; an existing copy is reused.
pub(super) fn save(id: &str, overrides: &BTreeMap<String, String>) -> Result<PathBuf> {
    let record = picture(id)?;
    let source = PathBuf::from(record["file"].as_str().unwrap_or_default());
    let words: Vec<String> = record["prompt"]
        .as_str()
        .unwrap_or_default()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(6)
        .map(str::to_lowercase)
        .collect();
    let name = if words.is_empty() {
        "picture".to_owned()
    } else {
        words.join("-")
    };
    let kind = source.extension().and_then(|e| e.to_str()).unwrap_or("png");
    let dir = pictures_folder(overrides);
    let cannot = || Fault::invalid(format!("Could not save the picture in {}.", dir.display()));
    fs::create_dir_all(&dir).map_err(|_| cannot())?;
    let target = dir.join(format!("{name}-{}.{kind}", &id[..6]));
    if !target.exists() && !target.is_symlink() {
        let data = fs::read(&source).map_err(|_| Fault::invalid(GONE))?;
        let mut out = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&target)
            .map_err(|_| cannot())?;
        out.write_all(&data).map_err(|_| cannot())?;
    }
    Ok(target)
}
/// The MIME type of a kept picture file, for the clipboard.
pub(super) fn mime(file: &Path) -> &'static str {
    match file.extension().and_then(|e| e.to_str()) {
        Some("jpg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "image/png",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_and_kinds_are_strict() {
        assert!(valid("0123456789abcdef"));
        for bad in [
            "../etc/passwd000",
            "0123456789ABCDEF",
            "short",
            "0123456789abcdef0",
        ] {
            assert!(!valid(bad), "{bad}");
        }
        assert_eq!(suffix(b"\x89PNG\r\n"), Some(".png"));
        assert_eq!(suffix(b"\xff\xd8\xff\xe0"), Some(".jpg"));
        assert_eq!(suffix(b"RIFF....WEBP"), Some(".webp"));
        assert_eq!(suffix(b"<svg"), None);
        assert!(picture("../../secret0000").is_err());
    }
}
