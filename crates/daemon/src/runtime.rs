//! Own the session folder's lock and atomically publish two private files.
//! `platform::SessionDir` keeps every operation inside the folder that was
//! opened, even if somebody moves it or puts another one in its place.
use super::session::Result;
use happy_bot_platform::{self as platform, SessionDir, disk};
use serde_json::Value;
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
    time::Duration,
};

pub struct Published {
    directory: SessionDir,
    owned: Vec<(&'static str, fs::File, Vec<u8>)>,
}

/// Shared by session changes, chat turns and dirty UI surfaces. The installer
/// takes the exclusive side before switching an active desktop session.
pub fn hold_update() -> io::Result<Option<fs::File>> {
    let Some(dir) = platform::update_lock_dir() else {
        return Ok(None);
    };
    let mut options = fs::OpenOptions::new();
    // Windows locks only a file that is open for reading or full writing.
    options.create(true).read(true).append(true);
    let file = disk::open_plain(
        disk::private(&mut options),
        &dir.join("happy-bot-rust-update.lock"),
    )?;
    file.try_lock_shared()?;
    Ok(Some(file))
}

fn read_optional(dir: &SessionDir, name: &str) -> io::Result<Option<(fs::File, Vec<u8>)>> {
    match dir.read(name) {
        Ok(found) => Ok(Some(found)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn check_owner(directory: &SessionDir) -> Result<()> {
    let token = read_optional(directory, "token")?;
    let Some((published, bytes)) = read_optional(directory, "daemon.json")? else {
        if token.is_some() {
            return Err("runtime token has no identifiable owner".into());
        }
        return Ok(());
    };
    let state: Value = serde_json::from_slice(&bytes)?;
    let pid = state["pid"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or("invalid daemon pid")?;
    if !SessionDir::publisher_alive(pid, &published)? {
        return Ok(());
    }
    let addr =
        platform::session_address(state["base_url"].as_str().ok_or("invalid discovery URL")?)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(1)))
        .build()
        .into();
    // Probe without sending any credential. Preserve the files in both cases.
    match agent.get(format!("http://{addr}/health")).call() {
        Ok(_) | Err(ureq::Error::StatusCode(_)) => {
            Err("a live daemon already owns this runtime directory".into())
        }
        Err(_) => {
            Err("recorded daemon process is live but its endpoint could not be verified".into())
        }
    }
}
impl Published {
    pub fn open(root: PathBuf) -> Result<Self> {
        disk::private_dirs(&root)?;
        let mut directory = SessionDir::open(&root)?;
        directory
            .lock()
            .map_err(|_| "runtime directory is already in use")?;
        check_owner(&directory)?;
        directory.make_private()?;
        Ok(Self {
            directory,
            owned: Vec::new(),
        })
    }
    pub fn write(&mut self, name: &'static str, bytes: &[u8]) -> Result<()> {
        let dir = &self.directory;
        let tmp = format!(
            ".{name}.{:016x}",
            getrandom::u64().map_err(|e| e.to_string())?
        );
        let mut file = dir.create(&tmp)?;
        let mut publish = || -> Result<()> {
            file.write_all(bytes)?;
            dir.rename(&tmp, name)?;
            Ok(())
        };
        if let Err(err) = publish() {
            let _ = dir.remove(&tmp);
            return Err(err);
        }
        self.owned.push((name, file, bytes.to_vec()));
        Ok(())
    }
}
impl Drop for Published {
    fn drop(&mut self) {
        for (name, file, bytes) in self.owned.iter().rev() {
            if let Ok((current, stored)) = self.directory.read(name)
                && stored == *bytes
                && let (Ok(a), Ok(b)) = (disk::facts(file), disk::facts(&current))
                && (a.volume, a.file) == (b.volume, b.file)
            {
                let _ = self.directory.remove(name);
            }
        }
    }
}
