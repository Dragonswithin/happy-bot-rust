//! Path rules shared by the file, archive, trash and shell tools.
//!
//! A model gives paths as text: absolute, `~`-relative or relative to the chat's
//! selected project folder. `absolute` turns that into a lexically normalised
//! absolute path without following links, so a symlink is moved, copied or
//! trashed as itself, as in Happy Bot KDE's `os.path.abspath`. `checked` then
//! refuses Happy Bot's private stores (`platform::files::private_roots`,
//! relocated stores included), `/proc`, `/sys` and `/dev`, judged on both the
//! given and the resolved form, and with `tree` also a folder that contains a
//! private store, so a recursive copy, archive or trash cannot carry one out.
//! A regular file with several hard links has no canonical name and is refused,
//! matching `attachments::checked_path`.
//!
//! `system_reason` names the system locations (`SYSTEM_PATHS`, the reference
//! `shell_risk.SYSTEM_PATHS`) that make a write `danger`. `Identity` and
//! `Stamp` capture what a destination was when a call was assessed, so a
//! change between approval and execution is refused instead of overwritten.
//! Everything here is synchronous filesystem metadata work; callers run it on
//! a blocking thread when it may touch slow storage.
use super::{Fault, Result};
use crate::session::platform;
use std::{
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};

/// Locations whose change could stop the system working (Happy Bot KDE `shell_risk.SYSTEM_PATHS`).
pub(super) const SYSTEM_PATHS: &[&str] = &[
    "/boot",
    "/etc",
    "/usr",
    "/lib",
    "/lib64",
    "/bin",
    "/sbin",
    "/efi",
    "/sys",
    "/proc",
    "/dev",
    "/var/lib/pacman",
];

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for part in path.components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => {
                out.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    out
}

/// The absolute path a model-supplied value names, before any privacy check.
pub(super) fn absolute(workspace: &str, raw: &str) -> Result<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return Err(Fault::invalid("Give a path."));
    }
    let path = if raw == "~" {
        platform::home()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        platform::home().join(rest)
    } else if Path::new(raw).is_absolute() {
        raw.into()
    } else if !workspace.is_empty() {
        Path::new(workspace).join(raw)
    } else {
        return Err(Fault::invalid(
            "Use an absolute path or choose a project folder.",
        ));
    };
    Ok(normalize(&path))
}

/// The path with its deepest existing ancestor's links resolved. Works for paths that do not exist yet.
pub(super) fn resolved(path: &Path) -> PathBuf {
    let mut missing = vec![];
    let mut cursor = path.to_path_buf();
    loop {
        if let Ok(real) = cursor.canonicalize() {
            return missing.iter().rev().fold(real, |acc, part| acc.join(part));
        }
        match (cursor.file_name(), cursor.parent()) {
            (Some(name), Some(parent)) => {
                missing.push(name.to_owned());
                cursor = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

fn private() -> Fault {
    Fault::denied("Happy Bot keeps this location private.")
}

/// Refuse private stores and special filesystems; with `tree`, also a folder holding a private store.
pub(super) fn checked(path: &Path, tree: bool) -> Result<()> {
    let real = resolved(path);
    if ["/proc", "/sys", "/dev"]
        .iter()
        .any(|root| real.starts_with(root) || path.starts_with(root))
    {
        return Err(private());
    }
    for root in platform::files::private_roots() {
        if real.starts_with(&root)
            || path.starts_with(&root)
            || tree && (root.starts_with(&real) || root.starts_with(path))
        {
            return Err(private());
        }
    }
    if real.metadata().is_ok_and(|m| m.is_file() && m.nlink() != 1) {
        return Err(Fault::denied("That path contains private or special data."));
    }
    Ok(())
}

/// `absolute` followed by `checked` for a single (non-recursive) path.
pub(super) fn path(workspace: &str, raw: &str) -> Result<PathBuf> {
    let path = absolute(workspace, raw)?;
    checked(&path, false)?;
    Ok(path)
}

/// Whether something (a file, a folder or a dangling link) is at `path`.
pub(super) fn present(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// The approval reason for a system location, or `None` for an ordinary one.
pub(super) fn system_reason(path: &Path) -> Option<String> {
    let real = resolved(path);
    SYSTEM_PATHS
        .iter()
        .any(|root| real.starts_with(root) || path.starts_with(root))
        .then(|| format!("{} is a system location", path.display()))
}

/// `$XDG_DATA_HOME`, where the home trash and the recently-used list live.
pub(super) fn data_home() -> PathBuf {
    platform::xdg("XDG_DATA_HOME", &platform::home().join(".local/share"))
}

/// Whether `path` lies in a desktop trash folder: the home trash, or a volume's `.Trash` or `.Trash-UID`.
pub(super) fn in_trash(path: &Path) -> bool {
    let real = resolved(path);
    let home = resolved(&data_home().join("Trash"));
    real.starts_with(&home)
        || real.components().any(|part| {
            let name = part.as_os_str().to_string_lossy();
            name == ".Trash"
                || name
                    .strip_prefix(".Trash-")
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Where `source` ends up: inside `destination` if that is an existing folder.
pub(super) fn landing(source: &Path, destination: &Path) -> PathBuf {
    match source.file_name() {
        Some(name) if destination.is_dir() => destination.join(name),
        _ => destination.to_path_buf(),
    }
}

/// What a path is (device, inode, type and mode, size, modification time), without following a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Identity(u64, u64, u32, u64, i64, i64);
pub(super) fn identity(path: &Path) -> Option<Identity> {
    let m = path.symlink_metadata().ok()?;
    Some(Identity(
        m.dev(),
        m.ino(),
        m.mode(),
        m.size(),
        m.mtime(),
        m.mtime_nsec(),
    ))
}
impl Identity {
    pub fn is_file(&self) -> bool {
        self.2 & 0o170000 == 0o100000
    }
}

/// A file's identity plus its change time, to notice any write since it was assessed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stamp(Identity, i64, i64);
pub(super) fn stamp(path: &Path) -> Option<Stamp> {
    let m = path.symlink_metadata().ok()?;
    Some(Stamp(identity(path)?, m.ctime(), m.ctime_nsec()))
}
impl Stamp {
    pub fn is_file(&self) -> bool {
        self.0.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_need_a_project_and_are_normalised() {
        assert!(absolute("", "notes.txt").is_err());
        assert_eq!(
            absolute("/work/project", "src/../notes.txt").unwrap(),
            PathBuf::from("/work/project/notes.txt")
        );
        assert_eq!(absolute("", "/a/./b/../../c").unwrap(), PathBuf::from("/c"));
        assert!(absolute("", "bad\nname").is_err());
    }
    #[test]
    fn system_trash_and_landing_rules() {
        assert!(system_reason(Path::new("/etc/fstab")).is_some());
        assert!(system_reason(Path::new("/etcetera")).is_none());
        assert!(in_trash(Path::new("/media/disk/.Trash-1000/files/x")));
        assert!(!in_trash(Path::new("/media/disk/.Trashy/x")));
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.txt");
        assert_eq!(landing(&source, dir.path()), dir.path().join("a.txt"));
        assert_eq!(
            landing(&source, &dir.path().join("b.txt")),
            dir.path().join("b.txt")
        );
    }
    #[test]
    fn special_filesystems_and_hard_links_are_refused() {
        assert_eq!(
            checked(Path::new("/proc/self/environ"), false)
                .unwrap_err()
                .code,
            "denied"
        );
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("one");
        std::fs::write(&file, "x").unwrap();
        assert!(checked(&file, false).is_ok());
        std::fs::hard_link(&file, dir.path().join("two")).unwrap();
        assert!(checked(&file, false).is_err());
        assert!(checked(&dir.path().join("missing/child"), false).is_ok());
    }
}
