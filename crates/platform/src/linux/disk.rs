//! Private files, link-safe opening and file identity on Linux.
//!
//! `windows/disk.rs` offers the same functions, so shared code asks these
//! questions instead of using modes or descriptors itself. "Private" means
//! that only this user has access: mode 0700 or 0600, set when the entry is
//! created, without a moment in which others could open it.
//!
//! All calls are short system calls on the caller's thread and keep no state.
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::{
    fs::{self, DirBuilder, File, Metadata, OpenOptions, Permissions},
    io,
    os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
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

/// Rename within one volume. An existing target is an error, never replaced.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(io::Error::from)
}
/// Make a finished rename or creation in `dir` survive a power loss.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}
pub fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    file.read_at(buffer, offset)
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
