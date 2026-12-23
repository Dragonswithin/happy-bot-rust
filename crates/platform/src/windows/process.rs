//! Start programs and end them together with everything they started, on Windows.
//!
//! `linux/process.rs` offers the same functions. `prepare` starts the program
//! suspended and without a console window. `Tree::adopt` puts it into a job
//! object and only then lets it run, so no child can start outside the job.
//! Windows ends the whole job when its last handle closes, also when Happy Bot
//! itself crashes. A program cannot leave the job.
use std::{io, mem::size_of, os::windows::process::CommandExt, process::Command};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation},
    System::{
        Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
        },
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        Threading::{
            CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenProcess, OpenThread,
            PROCESS_SET_QUOTA, PROCESS_TERMINATE, ResumeThread, THREAD_SUSPEND_RESUME,
            TerminateProcess,
        },
    },
};

/// Let `command` start suspended and windowless, so that a `Tree` can own it.
/// It does nothing until `Tree::adopt`. Replaces the creation flags.
pub fn prepare(command: &mut Command) -> &mut Command {
    command.creation_flags((CREATE_SUSPENDED | CREATE_NO_WINDOW).0)
}
/// Let `command` start as an independent program that outlives this process.
/// Replaces the creation flags. The program also keeps nothing open for whoever
/// waits for the output of this process: Windows would pass that on unasked.
/// Programs that are meant to share the output still get it from the library.
pub fn detach(command: &mut Command) -> &mut Command {
    for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: plain calls about a handle of this process, which stays open.
        // A process without the stream has nothing to pass on.
        unsafe {
            if let Ok(handle) = GetStdHandle(stream) {
                let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
    command.creation_flags((CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW).0)
}

/// Closes a kernel handle that this crate opened.
#[derive(Debug)]
pub(super) struct Owned(pub(super) HANDLE);
// SAFETY: a kernel handle may be used and closed from any thread.
unsafe impl Send for Owned {}
// SAFETY: the calls made through a shared reference are thread-safe.
unsafe impl Sync for Owned {}
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: this value owns the open handle and closes it once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A started program with all of its children. Dropping it ends them at once.
#[derive(Debug)]
pub struct Tree {
    job: Owned,
    released: bool,
}
impl Tree {
    /// Own the program with this process ID, which `prepare` made ready, and
    /// let it run. On an error the program has been ended without running.
    pub fn adopt(pid: u32) -> io::Result<Self> {
        // SAFETY: plain calls with valid arguments. `pid` names a suspended
        // child whose handle the caller still holds, so it is not reused.
        unsafe {
            let process = Owned(OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_TERMINATE,
                false,
                pid,
            )?);
            let start = || -> io::Result<Self> {
                let tree = Self {
                    job: Owned(CreateJobObjectW(None, None)?),
                    released: false,
                };
                tree.limit(true)?;
                AssignProcessToJobObject(tree.job.0, process.0)?;
                resume(pid)?;
                Ok(tree)
            };
            start().inspect_err(|_| {
                let _ = TerminateProcess(process.0, 1);
            })
        }
    }
    fn limit(&self, end_with_handle: bool) -> io::Result<()> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        if end_with_handle {
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        }
        // SAFETY: `info` is the structure this information class expects.
        unsafe {
            SetInformationJobObject(
                self.job.0,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )?;
        }
        Ok(())
    }
    /// Windows has no polite request that every program understands, so this
    /// ends the tree at once.
    pub fn ask(&self) {
        self.kill();
    }
    pub fn kill(&self) {
        // SAFETY: the job handle is open.
        let _ = unsafe { TerminateJobObject(self.job.0, 1) };
    }
    /// The program ended by itself. Leave alone what it started on purpose.
    pub fn release(mut self) {
        self.released = self.limit(false).is_ok();
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        // Closing the handle would end the programs too, but with the exit
        // code of a success.
        if !self.released {
            self.kill();
        }
    }
}

/// Resume the threads of a process that was created suspended.
fn resume(pid: u32) -> io::Result<()> {
    // SAFETY: `entry` states its size, and each opened handle is owned here.
    unsafe {
        let threads = Owned(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?);
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut resumed = false;
        let mut next = Thread32First(threads.0, &mut entry);
        while next.is_ok() {
            if entry.th32OwnerProcessID == pid {
                let thread = Owned(OpenThread(
                    THREAD_SUSPEND_RESUME,
                    false,
                    entry.th32ThreadID,
                )?);
                if ResumeThread(thread.0) == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                resumed = true;
            }
            next = Thread32Next(threads.0, &mut entry);
        }
        if resumed {
            Ok(())
        } else {
            Err(io::Error::other("the program has no thread to start"))
        }
    }
}
