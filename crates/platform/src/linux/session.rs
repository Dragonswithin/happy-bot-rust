//! The session folder on Linux, used through one open descriptor.
//!
//! Every operation stays relative to the opened folder, also when somebody
//! moves it or puts another one in its place. `windows/session.rs` offers the
//! same type. The kernel releases the lock when the daemon ends in any way.
use super::uid;
use nix::{
    errno::Errno,
    fcntl::{OFlag, openat, renameat},
    sys::{signal::kill, stat::Mode},
    unistd::{Pid, UnlinkatFlags, unlinkat},
};
use std::{
    fs::{File, OpenOptions, Permissions},
    io,
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

pub struct SessionDir(File);
impl SessionDir {
    /// Open an existing folder of this user. A link is an error.
    pub fn open(root: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_DIRECTORY | nix::libc::O_NOFOLLOW)
            .open(root)?;
        if file.metadata()?.uid() != uid() {
            return Err(io::Error::other("runtime directory has a different owner"));
        }
        Ok(Self(file))
    }
    pub fn is_private(&self) -> io::Result<bool> {
        Ok(self.0.metadata()?.mode() & 0o777 == 0o700)
    }
    pub fn make_private(&self) -> io::Result<()> {
        self.0.set_permissions(Permissions::from_mode(0o700))
    }
    /// Claim the folder for one daemon, until this value is dropped.
    pub fn lock(&mut self) -> io::Result<()> {
        self.0.try_lock().map_err(io::Error::from)
    }
    /// Open a published file and check that only this user could have written
    /// or read it.
    pub(crate) fn open_file(&self, name: &str) -> io::Result<File> {
        let file = File::from(openat(
            &self.0,
            name,
            OFlag::O_RDONLY
                | OFlag::O_CLOEXEC
                | OFlag::O_NOFOLLOW
                | OFlag::O_NONBLOCK
                | OFlag::O_NOCTTY,
            Mode::empty(),
        )?);
        let meta = file.metadata()?;
        if !meta.is_file()
            || meta.uid() != uid()
            || meta.mode() & 0o777 != 0o600
            || meta.nlink() != 1
        {
            return Err(io::Error::other("unsafe discovery file"));
        }
        Ok(file)
    }
    /// Create a new private file for writing.
    pub fn create(&self, name: &str) -> io::Result<File> {
        let file = File::from(openat(
            &self.0,
            name,
            OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_WRONLY | OFlag::O_CLOEXEC,
            Mode::S_IRUSR | Mode::S_IWUSR,
        )?);
        // The umask may have removed more.
        file.set_permissions(Permissions::from_mode(0o600))?;
        Ok(file)
    }
    /// Rename a file of this folder. The target is replaced in one step.
    pub fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        renameat(&self.0, from, &self.0, to).map_err(io::Error::from)
    }
    pub fn remove(&self, name: &str) -> io::Result<()> {
        unlinkat(&self.0, name, UnlinkatFlags::NoRemoveDir).map_err(io::Error::from)
    }
    /// Whether the process that wrote this file still runs. The folder is
    /// removed at logout, so a reused process ID is unlikely.
    pub fn publisher_alive(pid: u32, _published: &File) -> io::Result<bool> {
        let id = i32::try_from(pid)
            .ok()
            .filter(|v| *v > 0)
            .ok_or_else(|| io::Error::other("invalid session PID"))?;
        // Signal zero checks liveness without delivering a signal or needing /proc.
        match kill(Pid::from_raw(id), None) {
            Ok(()) => Ok(true),
            Err(Errno::ESRCH) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
}
