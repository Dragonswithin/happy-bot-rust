//! The app window's process, seen from the daemon and the command line.
//!
//! The app (`desktop/bridge/main.cpp`) keeps `app.lock` in the session folder
//! open for writing while it runs. Windows then lets nobody else open the file
//! for writing, and its first line is the app's process ID. The app ends when
//! the event `QUIT` is set. Only programs of this user's Windows session reach
//! that event. A file left behind by a crash names no running app.
use super::*;
use ::windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SHARING_VIOLATION},
        System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent},
    },
    core::{PCWSTR, w},
};
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader},
    thread::sleep,
    time::{Duration, Instant},
};

/// `desktop/bridge/winhost.cpp` waits for the event with this name.
const QUIT: PCWSTR = w!(r"Local\HappyBot.Quit");

fn lock_file() -> PathBuf {
    runtime_root().join("app.lock")
}
pub fn running() -> bool {
    OpenOptions::new()
        .write(true)
        .open(lock_file())
        .is_err_and(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION.0 as i32))
}
/// Ask the app to end and wait until its program can be replaced. Blocks for at
/// most `limit`. Says whether an app was running.
pub fn end(limit: Duration) -> io::Result<bool> {
    if !running() {
        return Ok(false);
    }
    let file = File::open(lock_file())?;
    let mut line = String::new();
    BufReader::new(&file).read_line(&mut line)?;
    let pid = line.trim().parse().map_err(io::Error::other)?;
    // SAFETY: the name is a constant string, and the handle is closed once.
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, false, QUIT).map_err(|e| {
            if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() {
                io::Error::other("the app cannot be asked to end")
            } else {
                e.into()
            }
        })?;
        let asked = SetEvent(event);
        let _ = CloseHandle(event);
        asked?;
    }
    let deadline = Instant::now() + limit;
    while SessionDir::publisher_alive(pid, &file)? {
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        sleep(Duration::from_millis(50));
    }
    Ok(true)
}
