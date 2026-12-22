//! Reversible file and directory moves for the large downloads.
//!
//! A `Batch` moves one store at a time. On the same filesystem it renames with
//! `RENAME_NOREPLACE`. Across filesystems it copies into a staging directory
//! beside the destination, checks that each source is unchanged and publishes
//! the copy with one no-replace rename. Originals of cross-volume copies stay
//! until `commit`, after settings and helper units point at the new place.
//! Dropping an uncommitted batch reverses every finished step in reverse
//! order: renames go back, copies are deleted. An existing destination is never
//! replaced. Symlinks are copied as links, never followed. Special files abort
//! the move. Copies run on a blocking thread and check the job between 1 MiB
//! chunks through a `jobs::Probe` so `POST /storage/cancel` stops them promptly.
use super::{Fault, Path, PathBuf, Result, free, fs, json, store};
use crate::session::jobs::Probe;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{
    io::{Read, Write},
    os::unix::fs::{self as unix, DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
};

/// Space left free on the destination after a cross-volume copy.
pub(super) const MARGIN: u64 = 1024 * 1024 * 1024;
const CHUNK: usize = 1024 * 1024;

fn io(_: impl std::fmt::Display) -> Fault {
    Fault::failed("Could not move the data. Check permissions and the available disk space.")
}
fn conflict() -> Fault {
    Fault::new(
        "conflict",
        "A destination already exists or a file changed during the move. Choose an unused folder.",
    )
}
pub(super) fn rename(from: &Path, to: &Path) -> Result<()> {
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(|_| conflict())
}
/// Apparent size in bytes of a file or tree, without following links.
pub(super) fn size(p: &Path) -> u64 {
    let Ok(m) = p.symlink_metadata() else {
        return 0;
    };
    if m.is_dir() {
        fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .fold(0u64, |n, e| n.saturating_add(size(&e.path())))
    } else if m.is_file() {
        m.len()
    } else {
        0
    }
}
pub(super) fn remove(p: &Path) -> std::io::Result<()> {
    if p.symlink_metadata()?.is_dir() {
        fs::remove_dir_all(p)
    } else {
        fs::remove_file(p)
    }
}
/// Copy a tree exactly (modes, times and links) to a new path `to`. Used for
/// feature stores, whose owner checks the result before publishing it.
pub(super) fn replicate(from: &Path, to: &Path) -> Result<()> {
    copied(from, to, None, &mut 0, Modes::Exact)
}
/// Whether two existing paths share a filesystem.
pub(super) fn same_volume(a: &Path, b: &Path) -> bool {
    matches!((a.metadata(), b.metadata()), (Ok(x), Ok(y)) if x.dev() == y.dev())
}
fn keep_times(file: &fs::File, meta: &fs::Metadata) {
    use nix::sys::{stat::futimens, time::TimeSpec};
    let at = TimeSpec::new(meta.atime(), meta.atime_nsec());
    let mt = TimeSpec::new(meta.mtime(), meta.mtime_nsec());
    let _ = futimens(file, &at, &mt);
}
/// How a copy treats permissions. Downloads become private to the user.
/// Feature stores keep every mode bit, so services see the same tree.
#[derive(Clone, Copy, PartialEq)]
enum Modes {
    Private,
    Exact,
}
fn copied(from: &Path, to: &Path, job: Option<&Probe>, done: &mut u64, modes: Modes) -> Result<()> {
    if let Some(w) = job {
        w.check()?
    }
    let meta = from.symlink_metadata().map_err(io)?;
    if modes == Modes::Exact && meta.uid() != nix::unistd::getuid().as_raw() {
        return Err(Fault::invalid(format!(
            "{} belongs to another account or to a container, so the store was left where it is.",
            from.display()
        )));
    }
    let mask = if modes == Modes::Exact { 0o7777 } else { 0o700 };
    if meta.is_dir() {
        fs::DirBuilder::new().mode(0o700).create(to).map_err(io)?;
        for e in fs::read_dir(from).map_err(io)? {
            let item = e.map_err(io)?;
            copied(&item.path(), &to.join(item.file_name()), job, done, modes)?;
        }
        let dir = fs::File::open(to).map_err(io)?;
        if modes == Modes::Exact {
            dir.set_permissions(fs::Permissions::from_mode(meta.mode() & mask))
                .map_err(io)?;
            keep_times(&dir, &meta);
        }
        dir.sync_all().map_err(io)?;
    } else if meta.is_symlink() {
        unix::symlink(fs::read_link(from).map_err(io)?, to).map_err(io)?;
    } else if meta.is_file() {
        let mut src = fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
            .open(from)
            .map_err(io)?;
        if src.metadata().map_err(io)?.ino() != meta.ino() {
            return Err(conflict());
        }
        let mut dest = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(to)
            .map_err(io)?;
        let mut data = vec![0u8; CHUNK];
        let mut written = 0u64;
        loop {
            if let Some(w) = job {
                w.check()?
            }
            let n = src.read(&mut data).map_err(io)?;
            if n == 0 {
                break;
            }
            dest.write_all(&data[..n]).map_err(io)?;
            *done = done.saturating_add(n as u64);
            written += n as u64;
            if let Some(w) = job {
                w.update(json!({"done_bytes":*done}))
            }
        }
        if written != meta.len() {
            return Err(conflict());
        }
        dest.set_permissions(fs::Permissions::from_mode(meta.mode() & mask))
            .map_err(io)?;
        keep_times(&dest, &meta);
        dest.sync_all().map_err(io)?;
    } else {
        return Err(Fault::invalid(
            "The data folder contains a special file, so it was left where it is.",
        ));
    }
    let after = from.symlink_metadata().map_err(io)?;
    if meta.ino() != after.ino()
        || meta.dev() != after.dev()
        || (!meta.is_dir() && meta.modified().ok() != after.modified().ok())
    {
        return Err(conflict());
    }
    Ok(())
}

/// One finished step: source, destination and whether it was a rename.
struct Step {
    from: PathBuf,
    to: PathBuf,
    renamed: bool,
}
#[derive(Default)]
pub(super) struct Batch {
    steps: Vec<Step>,
    pub done: u64,
}
impl Batch {
    /// Move `from` to `to`, which must not exist yet.
    pub fn transfer(&mut self, from: &Path, to: &Path, work: Option<&Probe>) -> Result<()> {
        if from == to {
            return Ok(());
        }
        if let Some(w) = work {
            w.check()?
        }
        if to.starts_with(from) || from.is_symlink() || to.exists() || to.is_symlink() {
            return Err(conflict());
        }
        let parent = to.parent().ok_or_else(conflict)?;
        store::mkdir(parent).map_err(io)?;
        let renamed = same_volume(from, parent);
        if renamed {
            let n = size(from);
            rename(from, to)?;
            self.done = self.done.saturating_add(n);
        } else {
            if free(parent) < size(from).saturating_add(MARGIN) {
                return Err(Fault::failed(
                    "There is not enough free space there for what is already downloaded.",
                ));
            }
            let tmp = tempfile::Builder::new()
                .prefix(".happy-bot-move-")
                .tempdir_in(parent)
                .map_err(io)?;
            let staged = tmp.path().join("copy");
            copied(from, &staged, work, &mut self.done, Modes::Private)?;
            if let Some(w) = work {
                w.check()?
            }
            rename(&staged, to)?;
        }
        if let Some(w) = work {
            w.update(json!({"done_bytes":self.done}))
        }
        self.steps.push(Step {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            renamed,
        });
        Ok(())
    }
    pub fn moved(&self) -> bool {
        !self.steps.is_empty()
    }
    /// Keep the new copies and delete the originals of cross-volume copies.
    /// Returns the names whose old copy could not be removed.
    pub fn commit(mut self) -> Vec<String> {
        let mut left = vec![];
        for step in self.steps.drain(..) {
            if !step.renamed && remove(&step.from).is_err() {
                left.push(
                    step.from
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
            }
        }
        left
    }
}
impl Drop for Batch {
    fn drop(&mut self) {
        for step in self.steps.drain(..).rev() {
            if step.renamed {
                let _ = rename(&step.to, &step.from);
            } else {
                let _ = remove(&step.to);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rename_undo_and_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("a");
        fs::create_dir(&from).unwrap();
        fs::write(from.join("model"), b"weights").unwrap();
        let to = dir.path().join("new/a");
        {
            let mut batch = Batch::default();
            batch.transfer(&from, &to, None).unwrap();
            assert!(to.join("model").is_file() && !from.exists());
            assert_eq!(batch.done, 7);
        }
        assert!(
            from.join("model").is_file() && !to.exists(),
            "dropped batch undoes"
        );
        fs::create_dir_all(&to).unwrap();
        assert_eq!(
            Batch::default()
                .transfer(&from, &to, None)
                .unwrap_err()
                .code,
            "conflict"
        );
        let mut batch = Batch::default();
        assert!(batch.transfer(&from, &from.join("inside"), None).is_err());
        fs::remove_dir(&to).unwrap();
        batch.transfer(&from, &to, None).unwrap();
        assert!(batch.commit().is_empty());
        assert!(to.join("model").is_file() && !from.exists());
    }
    #[test]
    fn copy_keeps_links_and_rejects_special_files() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("a");
        fs::create_dir(&from).unwrap();
        fs::write(from.join("f"), b"x").unwrap();
        unix::symlink("f", from.join("l")).unwrap();
        let mut done = 0;
        copied(
            &from,
            &dir.path().join("b"),
            None,
            &mut done,
            Modes::Private,
        )
        .unwrap();
        assert_eq!(
            fs::read_link(dir.path().join("b/l")).unwrap(),
            Path::new("f")
        );
        assert_eq!(done, 1);
        nix::unistd::mkfifo(&from.join("p"), nix::sys::stat::Mode::S_IRWXU).unwrap();
        assert!(copied(&from, &dir.path().join("c"), None, &mut done, Modes::Exact).is_err());
    }
}
