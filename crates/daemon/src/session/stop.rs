//! When the daemon is asked to end, so that it can close its work first.
//!
//! On Linux systemd sends SIGTERM and a terminal SIGINT. Windows has no such
//! signal for a program without a console, so there the command line asks with
//! `POST /session/stop`, which needs the session token like every request. A
//! console that closes counts too. Create `Stop` before the token is published:
//! from then on a request to end is never missed.
use std::io;

#[cfg(target_os = "linux")]
pub(super) struct Stop([tokio::signal::unix::Signal; 2]);
#[cfg(target_os = "linux")]
impl Stop {
    pub fn listen() -> io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self([
            signal(SignalKind::terminate())?,
            signal(SignalKind::interrupt())?,
        ]))
    }
    pub async fn asked(&mut self) {
        let [terminate, interrupt] = &mut self.0;
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    }
}

#[cfg(windows)]
static REQUEST: tokio::sync::Notify = tokio::sync::Notify::const_new();
/// `POST /session/stop`. The answer is sent before the server closes.
#[cfg(windows)]
pub(super) fn request() {
    REQUEST.notify_one();
}
#[cfg(windows)]
pub(super) struct Stop {
    interrupt: tokio::signal::windows::CtrlC,
    pause: tokio::signal::windows::CtrlBreak,
    close: tokio::signal::windows::CtrlClose,
}
#[cfg(windows)]
impl Stop {
    pub fn listen() -> io::Result<Self> {
        use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close};
        Ok(Self {
            interrupt: ctrl_c()?,
            pause: ctrl_break()?,
            close: ctrl_close()?,
        })
    }
    pub async fn asked(&mut self) {
        tokio::select! {
            _ = REQUEST.notified() => {}
            _ = self.interrupt.recv() => {}
            _ = self.pause.recv() => {}
            _ = self.close.recv() => {}
        }
    }
}
