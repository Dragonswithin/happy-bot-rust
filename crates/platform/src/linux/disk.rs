//! Private files, link-safe opening and file identity on Linux.
//!
//! `windows/disk.rs` offers the same functions, so shared code asks these
//! questions instead of using modes or descriptors itself. "Private" means
//! that only this user has access: mode 0700 or 0600, set when the entry is
//! created, without a moment in which others could open it.
//!
//! All calls are short system calls on the caller's thread and keep no state.
use rustix::fs::{
    AtFlags, CWD, FlockOperation, RenameFlags, Timespec, Timestamps, flock, renameat_with,
    utimensat,
};
use std::{
    fmt,
    fs::{self, DirBuilder, File, Metadata, OpenOptions, Permissions},
    io,
    os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
};

/// What a file or folder is, apart from its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The same volume and file number mean the same file, whatever its name.
    pub volume: u64,
    pub file: u128,
    /// More than one name means another path reaches the same content.
    pub links: u64,
    pub mine: bool,
    /// Nobody else can read or change it.
    pub private: bool,
    /// Nobody else can change it.
    pub guarded: bool,
}
impl From<Metadata> for Facts {
    fn from(m: Metadata) -> Self {
        Self {
            volume: m.dev(),
            file: m.ino().into(),
            links: m.nlink(),
            mine: m.uid() == super::uid(),
            private: m.mode() & 0o077 == 0,
            guarded: m.mode() & 0o022 == 0,
        }
    }
}
pub fn facts(file: &File) -> io::Result<Facts> {
    file.metadata().map(Facts::from)
}
/// The facts of `path` itself, also when it is a link.
pub fn facts_at(path: &Path) -> io::Result<Facts> {
    fs::symlink_metadata(path).map(Facts::from)
}

/// Create one private folder. An existing entry is an error.
pub fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).create(path)
}
/// Create the missing folders of `path` as private ones. Existing folders
/// keep their access.
pub fn private_dirs(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(0o700).recursive(true).create(path)
}
/// Files these options create are private from the start.
pub fn private(options: &mut OpenOptions) -> &mut OpenOptions {
    options.mode(0o600)
}
/// Take everyone else's access to an existing file or folder away.
pub fn make_private(path: &Path) -> io::Result<()> {
    let mode = if path.metadata()?.is_dir() {
        0o700
    } else {
        0o600
    };
    fs::set_permissions(path, Permissions::from_mode(mode))
}

/// Open an ordinary file. A link as the last part, a folder or a device is an
/// error, and a pipe without a writer never blocks. Replaces custom flags.
pub fn open_plain(options: &OpenOptions, path: &Path) -> io::Result<File> {
    let file = options
        .clone()
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK | nix::libc::O_NOCTTY)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("not an ordinary file"));
    }
    Ok(file)
}

/// Like `open_plain`, to change a file while no other careful program does.
/// Waits for one that holds it.
pub fn open_alone(options: &OpenOptions, path: &Path) -> io::Result<File> {
    let file = open_plain(options, path)?;
    flock(&file, FlockOperation::LockExclusive)?;
    Ok(file)
}

/// The path without links, as `Path::canonicalize` gives it.
pub fn canonicalize(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}
/// Whether `path` is `root` or lies below it, by the names alone.
pub fn within(path: &Path, root: &Path) -> bool {
    path.starts_with(root)
}
/// Whether two different paths name the same entry by the case of letters
/// alone. Here such names are two entries.
pub fn recased(_: &Path, _: &Path) -> bool {
    false
}
/// Make a link at `at`, a path that is still free. `target` may be relative.
pub fn link(target: &Path, at: &Path) -> io::Result<()> {
    symlink(target, at)
}
/// Give a copy, also of a link or a folder, the times of its source.
pub fn keep_times(source: &Metadata, copy: &Path) -> io::Result<()> {
    let time = |tv_sec, nanoseconds: i64| Timespec {
        tv_sec,
        tv_nsec: nanoseconds as _,
    };
    let times = Timestamps {
        last_access: time(source.atime(), source.atime_nsec()),
        last_modification: time(source.mtime(), source.mtime_nsec()),
    };
    utimensat(CWD, copy, &times, AtFlags::SYMLINK_NOFOLLOW).map_err(io::Error::from)
}
/// Rename within one volume. An existing target is an error, never replaced.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(io::Error::from)
}
/// Give the finished file `new` the access that `old` has. Call `replace` next.
pub fn keep_access(old: &Path, new: &File) -> io::Result<()> {
    let mode = old.symlink_metadata()?.mode() & 0o777;
    new.set_permissions(Permissions::from_mode(mode))
}
/// Put the closed file `new` in the place of `old`, on the same volume.
pub fn replace(new: &Path, old: &Path) -> io::Result<()> {
    fs::rename(new, old)
}
/// Make a finished rename or creation in `dir` survive a power loss.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}
pub fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    file.read_at(buffer, offset)
}

/// Whether the system hides an entry, apart from a name with a dot.
pub fn concealed(_: &Metadata) -> bool {
    false
}
/// Whether reading a file would first download it.
pub fn elsewhere(_: &Metadata) -> bool {
    false
}

/// Bytes the user can still write to the volume of `path`, and its size.
#[derive(Clone, Copy, Debug)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}
pub fn space(path: &Path) -> io::Result<Space> {
    let v = rustix::fs::statvfs(path)?;
    Ok(Space {
        free: v.f_bavail.saturating_mul(v.f_frsize),
        total: v.f_blocks.saturating_mul(v.f_frsize),
    })
}

/// What is at a path, without following a link: which entry, and unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    volume: u64,
    file: u128,
    kind: u32,
    size: u64,
    modified: i128,
}
impl Identity {
    pub fn is_file(&self) -> bool {
        self.kind & 0o170000 == 0o100000
    }
}
/// An identity and the last change of any kind, to notice every write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp(Identity, i128);
impl Stamp {
    pub fn is_file(&self) -> bool {
        self.0.is_file()
    }
}
const SECOND: i128 = 1_000_000_000;
fn moment(seconds: i64, nanoseconds: i64) -> i128 {
    i128::from(seconds) * SECOND + i128::from(nanoseconds)
}
impl From<Metadata> for Stamp {
    fn from(m: Metadata) -> Self {
        let identity = Identity {
            volume: m.dev(),
            file: m.ino().into(),
            kind: m.mode(),
            size: m.size(),
            modified: moment(m.mtime(), m.mtime_nsec()),
        };
        Self(identity, moment(m.ctime(), m.ctime_nsec()))
    }
}
/// The document index stores this text, so its form must not change.
impl fmt::Display for Stamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(i, changed) = self;
        write!(f, "{}:{}:{}", i.volume, i.file, i.size)?;
        for time in [i.modified, *changed] {
            let (seconds, rest) = (time.div_euclid(SECOND), time.rem_euclid(SECOND));
            write!(f, ":{seconds}:{rest}")?;
        }
        Ok(())
    }
}
pub fn stamp(path: &Path) -> Option<Stamp> {
    path.symlink_metadata().ok().map(Stamp::from)
}
/// The stamp of an open file, whatever its name means by now.
pub fn stamp_of(file: &File) -> Option<Stamp> {
    file.metadata().ok().map(Stamp::from)
}
pub fn identity(path: &Path) -> Option<Identity> {
    stamp(path).map(|s| s.0)
}
