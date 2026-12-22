//! Start programs and end them together with everything they started, on Linux.
//!
//! `windows/process.rs` offers the same functions. `prepare` puts the program
//! at the head of a new process group before it runs, and a `Tree` signals that
//! group. A program that moves itself to another group or session escapes; the
//! sandbox closes that gap for untrusted commands.
use nix::{
    sys::signal::{Signal, killpg},
    unistd::Pid,
};
use std::{io, os::unix::process::CommandExt, process::Command};

/// Let `command` start apart from this process, so that a `Tree` can own it.
/// Call `Tree::adopt` right after starting it.
pub fn prepare(command: &mut Command) -> &mut Command {
    command.process_group(0)
}
/// Let `command` start as an independent program that outlives this process.
pub fn detach(command: &mut Command) -> &mut Command {
    command.process_group(0)
}

/// A started program with all of its children. Dropping it ends them at once.
#[derive(Debug)]
pub struct Tree(Option<Pid>);
impl Tree {
    /// Own the program with this process ID, which `prepare` made ready.
    pub fn adopt(pid: u32) -> io::Result<Self> {
        let id = i32::try_from(pid)
            .ok()
            .filter(|id| *id > 1)
            .ok_or_else(|| io::Error::other("invalid process ID"))?;
        Ok(Self(Some(Pid::from_raw(id))))
    }
    /// Ask every process to end. One that needs a moment can finish first.
    pub fn ask(&self) {
        self.signal(Signal::SIGTERM);
    }
    pub fn kill(&self) {
        self.signal(Signal::SIGKILL);
    }
    fn signal(&self, signal: Signal) {
        if let Some(id) = self.0 {
            let _ = killpg(id, signal);
        }
    }
    /// The program ended by itself. Leave alone what it started on purpose.
    pub fn release(mut self) {
        self.0 = None;
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        self.kill();
    }
}
