//! The session folder on Windows, held open so that it stays in place.
//!
//! `linux/session.rs` offers the same type. Windows has no calls relative to
//! an open folder in its documented file API. The handle from `disk::pin`
//! gives the same assurance: while it is open, nobody can rename, delete or
//! replace this folder or the folders above it, so its path keeps its meaning.
//!
//! The daemon's lock is a file in the folder, because Windows locks files only.
//! The system releases it when the daemon ends in any way.
use super::disk;
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, WAIT_FAILED, WAIT_OBJECT_0},
    Storage::FileSystem::{FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, READ_CONTROL},
    System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        WaitForSingleObject,
    },
};

pub struct SessionDir {
    folder: File,
    path: PathBuf,
    lock: Option<File>,
}
impl SessionDir {
    /// Open an existing folder of this user. A link is an error.
    pub fn open(root: &Path) -> io::Result<Self> {
        let folder = disk::pin(root)?;
        if !disk::facts(&folder)?.mine {
            return Err(io::Error::other("runtime directory has a different owner"));
        }
        Ok(Self {
            folder,
            path: root.to_owned(),
            lock: None,
        })
    }
    pub fn is_private(&self) -> io::Result<bool> {
        Ok(disk::facts(&self.folder)?.private)
    }
    pub fn make_private(&self) -> io::Result<()> {
        disk::make_private(&self.path)
    }
    /// Claim the folder for one daemon, until this value is dropped.
    pub fn lock(&mut self) -> io::Result<()> {
        let file = disk::open_plain(
            OpenOptions::new().create(true).truncate(false).write(true),
            &self.path.join("lock"),
        )?;
        file.try_lock()?;
        self.lock = Some(file);
        Ok(())
    }
    /// Open a published file and check that only this user could have written
    /// or read it. The daemon may replace or remove it meanwhile.
    pub(crate) fn open_file(&self, name: &str) -> io::Result<File> {
        let file = disk::open_plain(OpenOptions::new().read(true), &self.path.join(name))?;
        let facts = disk::facts(&file)?;
        if !facts.mine || !facts.private || facts.links != 1 {
            return Err(io::Error::other("unsafe discovery file"));
        }
        Ok(file)
    }
    /// Create a new private file for writing.
    pub fn create(&self, name: &str) -> io::Result<File> {
        OpenOptions::new()
            .create_new(true)
            // The library asks for this before it uses the exact rights.
            .write(true)
            .access_mode((READ_CONTROL | FILE_GENERIC_WRITE | FILE_READ_ATTRIBUTES).0)
            .open(self.path.join(name))
    }
    /// Rename a file of this folder. The target is replaced in one step.
    pub fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(self.path.join(from), self.path.join(to))
    }
    pub fn remove(&self, name: &str) -> io::Result<()> {
        fs::remove_file(self.path.join(name))
    }
    /// Whether the process that wrote this file still runs. This folder
    /// survives a restart and Windows soon gives a process ID to another
    /// program. That program started after the file was written.
    pub fn publisher_alive(pid: u32, published: &File) -> io::Result<bool> {
        if pid == 0 {
            return Err(io::Error::other("invalid session PID"));
        }
        // SAFETY: the handle is checked, used while open and closed once. All
        // outputs are valid for the call.
        let started = unsafe {
            let process = match OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                pid,
            ) {
                Ok(process) => process,
                Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(false),
                Err(e) => return Err(e.into()),
            };
            let (mut created, mut other) = (FILETIME::default(), [FILETIME::default(); 3]);
            let [exit, kernel, user] = &mut other;
            let times = GetProcessTimes(process, &mut created, exit, kernel, user);
            let state = WaitForSingleObject(process, 0);
            let _ = CloseHandle(process);
            times?;
            match state {
                WAIT_OBJECT_0 => return Ok(false),
                WAIT_FAILED => return Err(io::Error::last_os_error()),
                _ => created,
            }
        };
        Ok(system_time(started) <= published.metadata()?.modified()?)
    }
}

/// Windows counts 100 ns steps since 1601.
fn system_time(time: FILETIME) -> SystemTime {
    let steps = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    let since_1601 =
        Duration::from_secs(steps / 10_000_000) + Duration::from_nanos(steps % 10_000_000 * 100);
    SystemTime::UNIX_EPOCH + since_1601 - Duration::from_secs(11_644_473_600)
}
