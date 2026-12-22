//! Own the session directory lock and atomically publish two private files.
//! All operations stay relative to the opened directory even if it moves.
use super::session::Result;
use happy_bot_platform as platform;
use nix::{
    fcntl::{OFlag, openat, renameat},
    sys::stat::Mode,
    unistd::{UnlinkatFlags, unlinkat},
};
use serde_json::Value;
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::PathBuf,
    time::Duration,
};

pub struct Published {
    directory: fs::File,
    owned: Vec<(&'static str, fs::File, Vec<u8>)>,
}

/// Shared by session changes, chat turns and dirty UI surfaces. The installer
/// takes the exclusive side before switching an active desktop session.
pub fn hold_update() -> io::Result<Option<fs::File>> {
    use std::os::unix::fs::OpenOptionsExt;
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
    else {
        // Manual foreground runs without a user manager have no live installer.
        return Ok(None);
    };
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(nix::libc::O_NOFOLLOW)
        .open(dir.join("happy-bot-rust-update.lock"))?;
    file.try_lock_shared()?;
    Ok(Some(file))
}

fn read_optional(dir: &fs::File, name: &str) -> io::Result<Option<Vec<u8>>> {
    match platform::read_session_file(dir, name) {
        Ok((_, bytes)) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn check_owner(directory: &fs::File) -> Result<()> {
    let token = read_optional(directory, "token")?;
    let Some(bytes) = read_optional(directory, "daemon.json")? else {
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
    if !platform::pid_alive(pid)? {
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
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)?;
        let directory = platform::open_runtime(&root)?;
        directory
            .try_lock()
            .map_err(|_| "runtime directory is already in use")?;
        check_owner(&directory)?;
        directory.set_permissions(fs::Permissions::from_mode(0o700))?;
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
        let mut file = fs::File::from(openat(
            dir,
            tmp.as_str(),
            OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_WRONLY | OFlag::O_CLOEXEC,
            Mode::S_IRUSR | Mode::S_IWUSR,
        )?);
        let mut publish = || -> Result<()> {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            file.write_all(bytes)?;
            renameat(dir, tmp.as_str(), dir, name)?;
            Ok(())
        };
        if let Err(err) = publish() {
            let _ = unlinkat(dir, tmp.as_str(), UnlinkatFlags::NoRemoveDir);
            return Err(err);
        }
        self.owned.push((name, file, bytes.to_vec()));
        Ok(())
    }
}
impl Drop for Published {
    fn drop(&mut self) {
        for (name, file, bytes) in self.owned.iter().rev() {
            if let Ok((current, stored)) = platform::read_session_file(&self.directory, name)
                && stored == *bytes
                && let (Ok(a), Ok(b)) = (file.metadata(), current.metadata())
                && (a.dev(), a.ino()) == (b.dev(), b.ino())
            {
                let _ = unlinkat(&self.directory, *name, UnlinkatFlags::NoRemoveDir);
            }
        }
    }
}
