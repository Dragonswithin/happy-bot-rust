//! Which documents the index may read, and how their bytes are opened.
//!
//! The user chooses the folders. `folder` accepts only a visible, readable one
//! outside Happy Bot's private stores, and `Exclusions` leaves out hidden and
//! generated folders, each system's own folders and, on Plasma, what the
//! desktop's file index is told to skip. `walk` follows no links. `open` checks
//! a file again before `bytes` reads it, since it can change after the walk.
use super::{Index, text};
use crate::session::{
    api::{Fault, Result},
    platform,
};
use happy_bot_core::schema::SemanticSearch;
use happy_bot_platform::disk;
use std::{
    collections::BTreeSet,
    fs::{self, File, Metadata},
    io::Read,
    path::{Path, PathBuf},
};

fn hidden(path: &Path) -> bool {
    !path.is_absolute()
        || path.parent().is_none()
        || platform::files::system_view(path)
        || path.starts_with("/run/user")
        || path
            .components()
            .any(|part| part.as_os_str().as_encoded_bytes().starts_with(b"."))
        || path
            .to_str()
            .is_none_or(|v| v.chars().any(char::is_control))
}
pub(super) fn folder(path: &str) -> Result<PathBuf> {
    let p = Path::new(path);
    if hidden(p)
        || !disk::canonicalize(p).is_ok_and(|loc| loc == p)
        || platform::files::private_roots()
            .iter()
            .any(|root| disk::within(p, root))
        || fs::read_dir(p).is_err()
    {
        return Err(Fault::invalid(
            "Choose a visible, readable document folder directly.",
        ));
    }
    Ok(p.to_owned())
}
/// The rules of KDE's file index, which the document index follows too.
#[cfg(target_os = "linux")]
fn desktop_rules() -> Vec<u8> {
    happy_bot_core::read_regular(&platform::config_root().join("baloofilerc"), 1024 * 1024)
        .unwrap_or_default()
}
#[cfg(windows)]
fn desktop_rules() -> Vec<u8> {
    Vec::new()
}
/// Folders Windows hides by an attribute instead of a leading dot.
const SYSTEM_FOLDERS: &[&str] = if cfg!(windows) {
    &["AppData", "$RECYCLE.BIN", "System Volume Information"]
} else {
    &[]
};
pub(super) struct Exclusions {
    names: BTreeSet<String>,
    folders: Vec<PathBuf>,
}
impl Exclusions {
    pub fn load() -> Self {
        let mut names = [
            "node_modules",
            "node_packages",
            "venv",
            "site-packages",
            "__pycache__",
            "build",
            "dist",
            "target",
            "CMakeFiles",
            "lost+found",
            "core-dumps",
        ]
        .into_iter()
        .chain(SYSTEM_FOLDERS.iter().copied())
        .map(str::to_string)
        .collect::<BTreeSet<_>>();
        let mut folders = platform::files::private_roots();
        let home = platform::home().to_string_lossy().to_string();
        for line in String::from_utf8_lossy(&desktop_rules()).lines() {
            let Some((key, values)) = line.split_once('=') else {
                continue;
            };
            for val in values.split(',').map(str::trim).filter(|v| !v.is_empty()) {
                if key.trim().starts_with("exclude folders") {
                    let mut val = val.replace("$HOME", &home);
                    if val.starts_with('~') {
                        val.replace_range(..1, &home)
                    }
                    let path = PathBuf::from(val);
                    if path.is_absolute() {
                        folders.push(disk::canonicalize(&path).unwrap_or(path));
                    }
                } else if key.trim() == "exclude filters" && !val.contains(['*', '?', '[']) {
                    names.insert(val.to_string());
                }
            }
        }
        Self { names, folders }
    }
    fn excluded(&self, path: &Path) -> bool {
        hidden(path)
            || self.folders.iter().any(|root| disk::within(path, root))
            || path.components().any(|c| {
                c.as_os_str()
                    .to_str()
                    .is_some_and(|s| self.names.contains(s))
            })
    }
    pub fn allowed(&self, path: &Path, cfg: &SemanticSearch) -> bool {
        !self.excluded(path)
            && cfg.folders.iter().any(|root| path.starts_with(root))
            && text::supported(path, cfg.ocr)
    }
    pub fn walk(&self, cfg: &SemanticSearch, state: &Index) -> Result<Vec<PathBuf>> {
        let mut stack = cfg
            .folders
            .iter()
            .map(|root| folder(root))
            .collect::<Result<Vec<_>>>()?;
        let mut files = BTreeSet::new();
        let mut visited = BTreeSet::new();
        while let Some(dir) = stack.pop() {
            if state.stopped() {
                break;
            }
            if self.excluded(&dir)
                || !visited.insert(dir.clone())
                || !disk::canonicalize(&dir).is_ok_and(|d| d == dir)
            {
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for item in entries.flatten() {
                if state.stopped() {
                    break;
                }
                let path = item.path();
                if self.excluded(&path) {
                    continue;
                }
                let Ok(kind) = item.file_type() else { continue };
                if kind.is_dir() {
                    stack.push(path)
                } else if kind.is_file()
                    && text::supported(&path, cfg.ocr)
                    && item.metadata().is_ok_and(|m| usable(&path, &m, cfg))
                    && !platform::files::aliased(&path)
                {
                    files.insert(path);
                }
            }
        }
        Ok(files.into_iter().collect())
    }
}
fn usable(path: &Path, m: &Metadata, cfg: &SemanticSearch) -> bool {
    m.is_file()
        && !platform::files::runs_code(path, m)
        && (cfg.max_file_mb == 0 || m.len() <= cfg.max_file_mb as u64 * 1024 * 1024)
}
pub(super) fn open(path: &Path, cfg: &SemanticSearch) -> Option<(File, String)> {
    if hidden(path) || disk::canonicalize(path).ok()? != path {
        return None;
    }
    let file = disk::open_plain(File::options().read(true), path).ok()?;
    let stamp = disk::stamp_of(&file)?;
    if !usable(path, &file.metadata().ok()?, cfg)
        || disk::facts(&file).ok()?.links != 1
        || disk::canonicalize(path).ok()? != path
        || disk::stamp(path)? != stamp
    {
        return None;
    }
    Some((file, stamp.to_string()))
}
pub(super) fn bytes(file: File, path: &Path, cfg: &SemanticSearch) -> Option<Vec<u8>> {
    let plain = path.extension().is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().to_str(),
            Some("md" | "txt" | "markdown" | "rst")
        )
    });
    let limit = if plain {
        cfg.max_chars as u64 * 4
    } else {
        256 * 1024 * 1024
    };
    if !plain && file.metadata().ok()?.len() > limit {
        return None;
    }
    let mut bytes = vec![];
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > limit as usize {
        if !plain {
            return None;
        }
        bytes.truncate(limit as usize);
        if let Err(e) = std::str::from_utf8(&bytes)
            && e.error_len().is_none()
        {
            bytes.truncate(e.valid_up_to());
        }
    }
    Some(bytes)
}
