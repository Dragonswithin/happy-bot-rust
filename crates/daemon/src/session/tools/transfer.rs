//! Publish moves and copies without overwriting a competing writer's destination.
//!
//! Port of Happy Bot KDE `file_transfer.py`. A copy is staged under a private
//! name in the destination's folder and published with `renameat2`'s
//! `RENAME_NOREPLACE`, so a name that appears meanwhile is never clobbered. A
//! replaced destination is first renamed aside (and checked to be the item
//! that was assessed) and restored if publication fails; only after success is
//! it removed. A cross-device move holds the source under a private name while
//! it is copied and puts it back on failure. A copied tree checks every member
//! against the private stores (`paths::checked`) and keeps links as links.
//!
//! Blocking: whole-tree copies; run on a blocking thread. The Linux lease the
//! reference takes on a replaced regular file is not taken here; the identity
//! is re-checked immediately before the rename instead.
use super::{
    Fault, Result,
    paths::{self, Identity},
};
use crate::session::store;
use rustix::fs::{CWD, RenameFlags, Timestamps, renameat_with, utimensat};
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
};

/// Rename without replacing anything already at `to`.
pub(super) fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(io::Error::from)
}

/// A new private folder beside `near`, for staging.
pub(super) fn staging(near: &Path, prefix: &str) -> io::Result<PathBuf> {
    let id = store::random_id().map_err(|e| io::Error::other(e.message))?;
    let dir = near.join(format!("{prefix}{}", &id[..12]));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    Ok(dir)
}

fn remove(path: &Path) -> io::Result<()> {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn copy_times(source: &fs::Metadata, target: &Path) -> io::Result<()> {
    let times = Timestamps {
        last_access: rustix::fs::Timespec {
            tv_sec: source.atime(),
            tv_nsec: source.atime_nsec() as _,
        },
        last_modification: rustix::fs::Timespec {
            tv_sec: source.mtime(),
            tv_nsec: source.mtime_nsec() as _,
        },
    };
    utimensat(CWD, target, &times, rustix::fs::AtFlags::SYMLINK_NOFOLLOW).map_err(io::Error::from)
}

/// Copy a file, link or folder tree, preserving modes and times, refusing private members.
fn copy(source: &Path, target: &Path) -> std::result::Result<(), String> {
    let io = |e: io::Error| e.to_string();
    let meta = source.symlink_metadata().map_err(io)?;
    if meta.is_dir() {
        paths::checked(source, true).map_err(|e| e.message)?;
        fs::create_dir(target).map_err(io)?;
        let mut items: Vec<_> = fs::read_dir(source)
            .map_err(io)?
            .collect::<io::Result<_>>()
            .map_err(io)?;
        items.sort_by_key(|i| i.file_name());
        for item in items {
            copy(&item.path(), &target.join(item.file_name()))?;
        }
        fs::set_permissions(target, meta.permissions()).map_err(io)?;
    } else if meta.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(source).map_err(io)?, target).map_err(io)?;
    } else {
        paths::checked(source, false).map_err(|e| e.message)?;
        if !meta.is_file() {
            return Err(format!("{} is not a regular file", source.display()));
        }
        fs::copy(source, target).map_err(io)?;
    }
    copy_times(&meta, target).map_err(io)
}

fn changed() -> String {
    "The destination changed after it was checked.".into()
}

fn publish(
    source: &Path,
    destination: &Path,
    expected: Option<Identity>,
    moving: bool,
    pending: &Path,
    previous: &Path,
) -> std::result::Result<(), String> {
    let io = |e: io::Error| e.to_string();
    let parent = destination.parent().ok_or_else(changed)?;
    let cross = moving
        && source.symlink_metadata().map_err(io)?.dev() != parent.metadata().map_err(io)?.dev();
    let mut held = None;
    if cross {
        let room = staging(source.parent().ok_or_else(changed)?, ".happy-bot-move-").map_err(io)?;
        let keep = room.join(source.file_name().ok_or_else(changed)?);
        rename_new(source, &keep).map_err(io)?;
        if let Err(e) = copy(&keep, pending) {
            return Err(match rename_new(&keep, source) {
                Ok(()) => {
                    let _ = fs::remove_dir(&room);
                    e
                }
                Err(_) => format!(
                    "The source name is occupied. The original is preserved at {}.",
                    keep.display()
                ),
            });
        }
        held = Some((room, keep));
    } else if !moving {
        copy(source, pending)?;
    }
    let result = (|| {
        if expected.is_some() {
            if paths::identity(destination) != expected {
                return Err(changed());
            }
            rename_new(destination, previous).map_err(io)?;
            if paths::identity(previous) != expected {
                return Err(changed());
            }
        }
        let from = if moving && !cross { source } else { pending };
        rename_new(from, destination).map_err(io)
    })();
    match (&result, &held) {
        (Ok(()), Some((room, keep))) => {
            remove(keep).map_err(io)?;
            let _ = fs::remove_dir(room);
        }
        (Err(_), Some((room, keep))) if rename_new(keep, source).is_ok() => {
            let _ = fs::remove_dir(room);
        }
        _ => {}
    }
    result
}

/// Move or copy `source` to the exact path `destination`, which must still be `expected`.
pub(super) fn transfer(
    source: &Path,
    destination: &Path,
    expected: Option<Identity>,
    moving: bool,
) -> std::result::Result<(), String> {
    let io = |e: io::Error| e.to_string();
    let parent = destination.parent().ok_or_else(changed)?;
    fs::create_dir_all(parent).map_err(io)?;
    if paths::identity(destination) != expected {
        return Err(changed());
    }
    if expected.is_some()
        && destination.symlink_metadata().is_ok_and(|m| m.is_dir())
        && fs::read_dir(destination).map_err(io)?.next().is_some()
    {
        return Err(format!(
            "{} is a folder that is not empty",
            destination.display()
        ));
    }
    let room = staging(parent, ".happy-bot-transfer-").map_err(io)?;
    let (pending, previous) = (room.join("copy"), room.join("previous"));
    let result = publish(source, destination, expected, moving, &pending, &previous);
    let mut outcome = result.clone();
    if result.is_err() && paths::present(&previous) && rename_new(&previous, destination).is_err() {
        outcome = Err(format!(
            "The destination changed. The previous item is preserved at {}.",
            previous.display()
        ));
    } else if result.is_ok() {
        // An emptiness-checked folder or a single replaced item: never a recursive delete.
        match previous.symlink_metadata() {
            Ok(m) if m.is_dir() => fs::remove_dir(&previous).map_err(io)?,
            Ok(_) => fs::remove_file(&previous).map_err(io)?,
            Err(_) => {}
        }
    }
    let _ = remove(&pending);
    if !paths::present(&previous) {
        let _ = fs::remove_dir(&room);
    }
    outcome
}

/// Report a transfer failure in the reference's words.
pub(super) fn failure(moving: bool, source: &Path, error: String) -> Fault {
    Fault::failed(format!(
        "could not {} {}: {error}",
        if moving { "move" } else { "copy" },
        source.display()
    ))
}

/// Publish a staged output under a name that must still be free.
pub(super) fn publish_new(pending: &Path, target: &Path) -> Result<()> {
    rename_new(pending, target).map_err(|e| {
        Fault::failed(if e.kind() == io::ErrorKind::AlreadyExists {
            format!(
                "{} already exists; choose another name (nothing is replaced)",
                target.display()
            )
        } else {
            format!("could not save {}: {e}", target.display())
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_move_and_replace_keep_the_exact_items() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        fs::create_dir(&a).unwrap();
        fs::write(a.join("one.txt"), "1").unwrap();
        std::os::unix::fs::symlink("one.txt", a.join("link")).unwrap();
        let b = dir.path().join("b");
        transfer(&a, &b, None, false).unwrap();
        assert_eq!(fs::read_to_string(b.join("one.txt")).unwrap(), "1");
        assert_eq!(fs::read_link(b.join("link")).unwrap(), Path::new("one.txt"));
        assert!(a.join("one.txt").exists());
        let target = dir.path().join("target.txt");
        fs::write(&target, "old").unwrap();
        let wrong = transfer(&a.join("one.txt"), &target, None, true);
        assert!(wrong.is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");
        let id = paths::identity(&target);
        transfer(&a.join("one.txt"), &target, id, true).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "1");
        assert!(!a.join("one.txt").exists());
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(".happy-bot"))
            .collect();
        assert!(leftovers.is_empty());
    }
}
