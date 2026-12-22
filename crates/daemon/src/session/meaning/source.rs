use super::{Index, text};
use crate::session::{
    api::{Fault, Result},
    platform,
};
use happy_bot_core::schema::SemanticSearch;
use std::{
    collections::BTreeSet,
    fs::{self, File, Metadata},
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

fn hidden(path: &Path) -> bool {
    !path.is_absolute()
        || path == Path::new("/")
        || ["/dev", "/run/user", "/sys", "/proc"]
            .iter()
            .any(|p| path.starts_with(p))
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
        || !p.canonicalize().is_ok_and(|loc| loc == p)
        || platform::files::private_roots()
            .iter()
            .any(|root| p.starts_with(root))
        || fs::read_dir(p).is_err()
    {
        return Err(Fault::invalid(
            "Choose a visible, readable document folder directly.",
        ));
    }
    Ok(p.to_owned())
}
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
        .map(str::to_string)
        .collect::<BTreeSet<_>>();
        let mut folders = platform::files::private_roots();
        let home = platform::home().to_string_lossy().to_string();
        if let Ok(data) =
            happy_bot_core::read_regular(&platform::config_root().join("baloofilerc"), 1024 * 1024)
        {
            for line in String::from_utf8_lossy(&data).lines() {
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
                            folders.push(path.canonicalize().unwrap_or(path));
                        }
                    } else if key.trim() == "exclude filters" && !val.contains(['*', '?', '[']) {
                        names.insert(val.to_string());
                    }
                }
            }
        }
        Self { names, folders }
    }
    fn excluded(&self, path: &Path) -> bool {
        hidden(path)
            || self.folders.iter().any(|root| path.starts_with(root))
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
                || !dir.canonicalize().is_ok_and(|d| d == dir)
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
                    && item.metadata().is_ok_and(|m| usable(&m, cfg))
                {
                    files.insert(path);
                }
            }
        }
        Ok(files.into_iter().collect())
    }
}
fn usable(m: &Metadata, cfg: &SemanticSearch) -> bool {
    m.is_file()
        && m.nlink() == 1
        && m.mode() & 0o111 == 0
        && (cfg.max_file_mb == 0 || m.len() <= cfg.max_file_mb as u64 * 1024 * 1024)
}
pub(super) fn identity(m: &Metadata) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        m.dev(),
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    )
}
pub(super) fn open(path: &Path, cfg: &SemanticSearch) -> Option<(File, String)> {
    if hidden(path) || path.canonicalize().ok()? != path {
        return None;
    }
    let file = File::options()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK | nix::libc::O_NOCTTY)
        .open(path)
        .ok()?;
    let m = file.metadata().ok()?;
    if !usable(&m, cfg)
        || path.canonicalize().ok()? != path
        || identity(&path.symlink_metadata().ok()?) != identity(&m)
    {
        return None;
    }
    Some((file, identity(&m)))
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
