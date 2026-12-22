//! Start and end the session daemon on Windows, which has no user service manager.
//!
//! The app and the login entry call `happy-bot start`, and an update calls
//! `happy-bot stop`. The daemon runs without a console window and outlives its
//! caller. Its messages go to `daemon.log` in the private session folder and
//! are kept until the next start. The daemon itself makes sure that only one
//! runs, so two starts at the same time are harmless.
use crate::client::{Client, Result};
use happy_bot_platform::{SessionDir, disk, process, runtime_root};
use serde_json::{Value, json};
use std::{
    env,
    fs::{File, OpenOptions},
    io::ErrorKind,
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

const STARTING: Duration = Duration::from_secs(15);
/// The daemon gives a conversation that is running 30 seconds to close.
const ENDING: Duration = Duration::from_secs(40);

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
