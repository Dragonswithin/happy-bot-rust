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
//! On Windows, `absolute` also refuses a path that is not an ordinary one on a
//! drive (`happy_bot_core::paths`), because looking at `\\server\share` already
//! sends the user's sign-in there.
//!
//! `system_reason` names the system locations (`SYSTEM_PATHS`, the reference
//! `shell_risk.SYSTEM_PATHS`) that make a write `danger`. `Identity` and
//! `Stamp` capture what a destination was when a call was assessed, so a
//! change between approval and execution is refused instead of overwritten.
//! Everything here is synchronous filesystem metadata work; callers run it on
//! a blocking thread when it may touch slow storage.
use super::{Fault, Result};
use crate::session::platform;
use happy_bot_core::paths::is_local;
use happy_bot_platform::disk;
pub(super) use happy_bot_platform::disk::{Identity, Stamp, identity, recased, stamp};
use std::path::{Component, Path, PathBuf};

/// Locations whose change could stop the system working (Happy Bot KDE `shell_risk.SYSTEM_PATHS`).
#[cfg(target_os = "linux")]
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
/// Set by Windows itself, so they also hold when it lives on another drive.
#[cfg(windows)]
fn system_paths() -> Vec<PathBuf> {
    [
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ]
    .into_iter()
    .filter_map(std::env::var_os)
    .map(PathBuf::from)
    .filter(|p| p.is_absolute())
    .collect()
}
#[cfg(target_os = "linux")]
fn system_paths() -> Vec<PathBuf> {
    SYSTEM_PATHS.iter().map(PathBuf::from).collect()
}
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => out.push(part),
            // Stops at the root.
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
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
    } else if let Some(rest) = below_home(raw) {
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
    let path = normalize(&path);
    if !is_local(&path) {
        return Err(Fault::invalid(
            "Choose an ordinary file or folder on this computer.",
        ));
    }
    Ok(path)
}
/// What follows `~/`, which Windows users also write as `~\`.
pub(super) fn below_home(raw: &str) -> Option<&str> {
    raw.strip_prefix("~/")
        .or_else(|| raw.strip_prefix(r"~\").filter(|_| cfg!(windows)))
}

/// The path with its deepest existing ancestor's links resolved. Works for paths that do not exist yet.
pub(super) fn resolved(path: &Path) -> PathBuf {
    let mut missing = vec![];
    let mut cursor = path.to_path_buf();
    loop {
        if let Ok(real) = disk::canonicalize(&cursor) {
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
    if platform::files::system_view(&real) || platform::files::system_view(path) {
        return Err(private());
    }
    for root in platform::files::private_roots() {
        if disk::within(&real, &root)
            || disk::within(path, &root)
            || tree && (disk::within(&root, &real) || disk::within(&root, path))
        {
            return Err(private());
        }
    }
    if platform::files::aliased(&real) {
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
    system_paths()
        .iter()
        .any(|root| disk::within(&real, root) || disk::within(path, root))
        .then(|| format!("{} is a system location", path.display()))
}

/// `$XDG_DATA_HOME`, where the home trash and the recently-used list live.
#[cfg(target_os = "linux")]
pub(super) fn data_home() -> PathBuf {
    platform::xdg("XDG_DATA_HOME", &platform::home().join(".local/share"))
}

/// Whether `path` lies in a Recycle Bin, which each drive keeps in its first folder.
#[cfg(windows)]
pub(super) fn in_trash(path: &Path) -> bool {
    resolved(path)
        .components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case("$Recycle.Bin"))
}
/// Whether `path` lies in a desktop trash folder: the home trash, or a volume's `.Trash` or `.Trash-UID`.
#[cfg(target_os = "linux")]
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

/// Where `source` ends up: inside `destination` if that is an existing folder,
/// other than itself in another case.
pub(super) fn landing(source: &Path, destination: &Path) -> PathBuf {
    match source.file_name() {
        Some(name) if destination.is_dir() && !recased(source, destination) => {
            destination.join(name)
        }
        _ => destination.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same path on a Windows drive.
    fn native(path: &str) -> PathBuf {
        if cfg!(windows) {
            format!("C:{}", path.replace('/', "\\")).into()
        } else {
            path.into()
        }
    }
    #[test]
    fn relative_paths_need_a_project_and_are_normalised() {
        assert!(absolute("", "notes.txt").is_err());
        let project = native("/work/project");
        assert_eq!(
            absolute(project.to_str().unwrap(), "src/../notes.txt").unwrap(),
            native("/work/project/notes.txt")
        );
        let climbing = native("/a/./b/../../../c");
        assert_eq!(
            absolute("", climbing.to_str().unwrap()).unwrap(),
            native("/c")
        );
        assert!(absolute("", "bad\nname").is_err());
    }
    #[test]
    fn landing_puts_an_item_into_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.txt");
        assert_eq!(landing(&source, dir.path()), dir.path().join("a.txt"));
        assert_eq!(
            landing(&source, &dir.path().join("b.txt")),
            dir.path().join("b.txt")
        );
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn system_and_trash_locations_are_recognised() {
        assert!(system_reason(Path::new("/etc/fstab")).is_some());
        assert!(system_reason(Path::new("/etcetera")).is_none());
        assert!(in_trash(Path::new("/media/disk/.Trash-1000/files/x")));
        assert!(!in_trash(Path::new("/media/disk/.Trashy/x")));
        assert_eq!(
            checked(Path::new("/proc/self/environ"), false)
                .unwrap_err()
                .code,
            "denied"
        );
    }
    #[cfg(windows)]
    #[test]
    fn system_locations_are_recognised_in_any_spelling() {
        let windows = std::env::var("SystemRoot").unwrap();
        for path in [windows.to_uppercase(), windows.to_lowercase()] {
            let inside = Path::new(&path).join("System32").join("new.dll");
            assert!(system_reason(&inside).is_some(), "{path}");
        }
        assert!(system_reason(&PathBuf::from(format!("{windows} notes"))).is_none());
        assert!(in_trash(Path::new(r"C:\$RECYCLE.BIN\S-1-5-21\$R123.txt")));
        assert!(!in_trash(Path::new(r"C:\Recycle\a.txt")));
    }
    #[cfg(windows)]
    #[test]
    fn only_ordinary_windows_paths_are_accepted() {
        for path in [
            r"\\server\share\a.txt",
            "//server/share/a.txt",
            r"\\?\UNC\server\share\a.txt",
            r"\\.\pipe\name",
            r"C:\notes.txt:hidden",
            r"C:\folder\CON",
        ] {
            assert_eq!(
                absolute(r"C:\work", path).unwrap_err().code,
                "invalid",
                "{path}"
            );
        }
        let home = platform::home();
        assert_eq!(absolute("", r"~\a.txt").unwrap(), home.join("a.txt"));
        assert_eq!(absolute("", "~/a.txt").unwrap(), home.join("a.txt"));
        assert_eq!(
            absolute("", "c:/x/../a.txt").unwrap(),
            Path::new(r"c:\a.txt")
        );
    }
    #[test]
    fn a_second_name_for_a_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("one");
        std::fs::write(&file, "x").unwrap();
        assert!(checked(&file, false).is_ok());
        std::fs::hard_link(&file, dir.path().join("two")).unwrap();
        assert!(checked(&file, false).is_err());
        assert!(checked(&dir.path().join("missing").join("child"), false).is_ok());
    }
}
