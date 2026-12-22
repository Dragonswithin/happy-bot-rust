//! Start and end the session daemon on Windows, which has no user service manager.
//!
//! The app and the login entry call `happy-bot start`. Setup calls `happy-bot
//! quit` before it replaces or removes the programs (`desktop/windows/setup.iss`).
//! It ends the app window too, but only while nothing is unfinished: daemon and
//! app hold the lock of `update_lock_dir` for running work and unsent text.
//! `happy-bot stop` ends the daemon alone. The daemon runs without a console window and outlives its
//! caller. Its messages go to `daemon.log` in the private session folder and
//! are kept until the next start. The daemon itself makes sure that only one
//! runs, so two starts at the same time are harmless.
use crate::client::{Client, Result};
use happy_bot_platform::{SessionDir, app, disk, process, runtime_root, update_lock_dir};
use serde_json::{Value, json};
use std::{
    env,
    fs::{File, OpenOptions, TryLockError},
    io::ErrorKind,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

const STARTING: Duration = Duration::from_secs(15);
/// The daemon gives a conversation that is running 30 seconds to close.
const ENDING: Duration = Duration::from_secs(40);
const UNFINISHED: &str = "Happy Bot still has something unfinished. Let it finish its work, send or clear text you \
                          have typed, and close its search bar.";

fn running(url: Option<&str>) -> Result<Value> {
    Client::discover(url)?.status()
}

pub fn start(url: Option<&str>) -> Result<Value> {
    if let Ok(status) = running(url) {
        return Ok(status);
    }
    let folder = runtime_root();
    disk::private_dirs(&folder)?;
    let log = disk::private(OpenOptions::new().create(true).write(true).truncate(true))
        .open(folder.join("daemon.log"));
    let mut command = Command::new(env::current_exe()?.with_file_name("happy-bot-daemon.exe"));
    command
        .arg("--foreground")
        .current_dir(&folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // Another start may be writing it. The daemon works without a log.
        .stderr(log.map_or_else(|_| Stdio::null(), Stdio::from));
    process::detach(&mut command).spawn()?;
    let deadline = Instant::now() + STARTING;
    loop {
        match running(url) {
            Ok(status) => return Ok(status),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => sleep(Duration::from_millis(50)),
        }
    }
}

/// Ends the app and the daemon together. `app` in the answer says whether the
/// app ran, so that Setup can start it again.
pub fn quit(url: Option<&str>) -> Result<Value> {
    let folder = update_lock_dir().ok_or("Happy Bot's folder is unknown.")?;
    if !folder.is_dir() {
        return Ok(json!({"ok": true, "running": false, "app": false}));
    }
    // Held until both have ended, so that no new work begins meanwhile.
    let lock = disk::open_plain(
        disk::private(OpenOptions::new().create(true).read(true).append(true)),
        &folder.join("happy-bot-rust-update.lock"),
    )?;
    match lock.try_lock() {
        Err(TryLockError::WouldBlock) => return Err(UNFINISHED.into()),
        held => held?,
    }
    if let Ok(status) = running(url)
        && status["pending_work"] == true
    {
        return Err(UNFINISHED.into());
    }
    let window = app::end(ENDING)
        .map_err(|e| format!("Quit Happy Bot from its icon beside the clock first ({e})."))?;
    let mut ended = stop(url)?;
    ended["app"] = window.into();
    Ok(ended)
}

/// Returns once the daemon has ended, so that its program can be replaced. It
/// is no mistake when none was running.
pub fn stop(url: Option<&str>) -> Result<Value> {
    let ended = json!({"ok": true, "running": false});
    // The time of this file tells the daemon from a later program with its process ID.
    let published = match File::open(runtime_root().join("daemon.json")) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(ended),
        file => file?,
    };
    let state: Value = serde_json::from_reader(&published)?;
    let pid = state["pid"].as_u64().unwrap_or_default().try_into()?;
    if !SessionDir::publisher_alive(pid, &published)? {
        return Ok(ended);
    }
    Client::discover(url)?.request("POST", "/session/stop", &json!({}))?;
    let deadline = Instant::now() + ENDING;
    while SessionDir::publisher_alive(pid, &published).unwrap_or(true) {
        if Instant::now() >= deadline {
            return Err("Happy Bot is still finishing its work.".into());
        }
        sleep(Duration::from_millis(50));
    }
    Ok(ended)
}
