//! Stable XDG paths of the feature stores a user may relocate.
//!
//! `DIRECTORIES` and `FILES` list each relocatable kind's anchors, relative to
//! the data root, exactly as the reference `feature_locations.py` names them.
//! The daemon's `storage::features` owner moves them and records choices in
//! `feature-locations.json` beside the settings. This module only answers
//! where a store currently lives and whether an anchor symlink is trusted.
//!
//! A directory symlink is trusted only when it matches the recorded folder for
//! its kind and points at an existing private directory owned by the user.
//! Relocated targets join `files::private_roots`, so search, attachments and
//! file tools never expose them.
use super::{config_root, data_root, uid};
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub const STATE_LIMIT: u64 = 1024 * 1024;
pub const DIRECTORIES: &[(&str, &[&str])] = &[
    ("history", &["conversations"]),
    ("generated", &["pictures"]),
    ("voices", &["voices"]),
    ("speech", &["features/whisper", "features/wake"]),
    ("search", &["file-index", "features/file-embeddings"]),
    (
        "software",
        &["features/environments", "features/python", "features/cache"],
    ),
    ("web", &["features/searxng"]),
    ("calendar", &["radicale"]),
    ("home", &["homeassistant"]),
    ("backups", &["setup-backups"]),
    ("photo_service", &["immich"]),
];
pub const FILES: &[(&str, &[&str])] = &[
    (
        "photo_index",
        &["photo-index.sqlite", "features/place-names.sqlite"],
    ),
    ("accounting", &["spend.json"]),
    ("home", &["homeassistant-state.json"]),
    ("photo_service", &["immich-state.json"]),
];
pub fn known(kind: &str) -> bool {
    DIRECTORIES.iter().chain(FILES).any(|(k, _)| *k == kind)
}
/// The default paths of a kind's single files.
pub fn originals(kind: &str) -> Vec<PathBuf> {
    FILES
        .iter()
        .find(|(k, _)| *k == kind)
        .into_iter()
        .flat_map(|(_, files)| *files)
        .map(|s| data_root().join(s))
        .collect()
}
/// Directories that move for a kind, ending with the gathered-files folder
/// when the kind has single files.
pub fn anchors(kind: &str) -> Vec<PathBuf> {
    let mut paths: Vec<_> = DIRECTORIES
        .iter()
        .find(|(k, _)| *k == kind)
        .into_iter()
        .flat_map(|(_, dirs)| *dirs)
        .map(|s| data_root().join(s))
        .collect();
    if kind == "software" {
        let mut uv: Vec<_> = fs::read_dir(data_root().join("features"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_str().is_some_and(|s| s.starts_with("uv-")))
            .map(|e| e.path())
            .collect();
        uv.sort();
        paths.extend(uv);
    }
    if !originals(kind).is_empty() {
        paths.push(data_root().join(".feature-files").join(kind))
    }
    paths
}
pub fn state_file() -> PathBuf {
    config_root().join("happy-bot/feature-locations.json")
}
/// Where an anchor lives for a chosen folder; the anchor itself for "".
pub fn target(folder: &str, kind: &str, anchor: &Path) -> PathBuf {
    if folder.is_empty() {
        return anchor.to_path_buf();
    }
    Path::new(folder)
        .join(format!("HappyBotData-{}", uid()))
        .join(kind)
        .join(anchor.file_name().unwrap_or_default())
}
/// Whether `alias` is a symlink this user's recorded choice created.
pub fn valid_link(kind: &str, alias: &Path) -> bool {
    if !known(kind) || !anchors(kind).iter().any(|p| p == alias) {
        return false;
    }
    let Ok(raw) = happy_bot_core::read_regular(&state_file(), STATE_LIMIT) else {
        return false;
    };
    let Ok(data) = serde_json::from_slice::<Value>(&raw) else {
        return false;
    };
    let Some(folder) = data[kind]["folder"]
        .as_str()
        .filter(|s| Path::new(s).is_absolute())
    else {
        return false;
    };
    let dest = target(folder, kind, alias);
    fs::read_link(alias).is_ok_and(|link| link == dest) && valid_target(&dest)
}
/// Apply the reader's exact destination checks before publishing a moved store.
pub fn valid_target(dest: &Path) -> bool {
    dest.canonicalize().is_ok_and(|v| v == dest)
        && dest
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.uid() == uid() && m.mode() & 0o077 == 0)
}
/// The current path of one of a kind's single files (see `originals`).
pub fn feature_file(kind: &str, original: &Path) -> PathBuf {
    let dir = data_root().join(".feature-files").join(kind);
    if !original.exists() && !original.is_symlink() && (dir.is_dir() || dir.is_symlink()) {
        dir.join(original.file_name().unwrap_or_default())
    } else {
        original.to_path_buf()
    }
}
/// Real targets of relocated anchors, which stay private like the data root.
pub(super) fn relocated() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if data_root().join(".feature-files").exists() || state_file().is_file() {
        for (kind, _) in DIRECTORIES.iter().chain(FILES) {
            for path in anchors(kind) {
                if path.is_symlink()
                    && let Ok(dest) = path.canonicalize()
                {
                    roots.push(dest)
                }
            }
        }
    }
    roots
}
