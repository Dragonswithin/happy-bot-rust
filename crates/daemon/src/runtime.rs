//! Owns the Linux discovery directory lock and the token/state files published at startup.
//! Reads an existing PID and loopback endpoint before publication. A live owner, ambiguous
//! partial publication or unsafe directory fails startup. Each successful write retains its
//! file handle and bytes through shutdown so cleanup can recognize replacement or modification.
use super::linux::Result;
use happy_bot_platform as platform;
use serde_json::Value;
use std::{
    fs,
    io::{self, Write},
    net::{Ipv4Addr, SocketAddrV4},
    os::fd::AsRawFd,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};
pub struct Published {
    root: PathBuf,
    _lock: fs::File,
    owned: Vec<(PathBuf, fs::File, Vec<u8>)>,
}
fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(fs::read(path)?)),
        Ok(_) => Err(io::Error::other("unsafe discovery file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn check_owner(root: &Path) -> Result<()> {
    let token = read_optional(&root.join("token"))?;
    let Some(bytes) = read_optional(&root.join("daemon.json"))? else {
        if token.is_some() {
            return Err("runtime token has no identifiable owner".into());
        }
        return Ok(());
    };
    let state: Value = serde_json::from_slice(&bytes)?;
    let pid = state["pid"]
        .as_u64()
        .filter(|v| *v > 0 && *v <= i32::MAX as u64)
        .ok_or("invalid daemon pid")?;
    if !Path::new("/proc").join(pid.to_string()).try_exists()? {
        return Ok(());
    }
    let addr: SocketAddrV4 = state["base_url"]
        .as_str()
        .and_then(|v| v.strip_prefix("http://"))
        .ok_or("invalid discovery URL")?
        .parse()?;
    if *addr.ip() != Ipv4Addr::LOCALHOST {
        return Err("discovery address must be loopback".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(1)))
        .build()
        .into();
    // A refusal from an authenticated endpoint still establishes liveness. No token
    // needs to be sent to determine whether an HTTP server answers.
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
        let meta = fs::symlink_metadata(&root)?;
        if !meta.is_dir() || meta.uid() != platform::uid() {
            return Err("unsafe runtime directory".into());
        }
        let handle = fs::File::open(&root)?;
        let opened = handle.metadata()?;
        if (opened.dev(), opened.ino()) != (meta.dev(), meta.ino()) {
            return Err("runtime directory changed during open".into());
        }
        // Keep all publication and removal relative to this particular directory.
        let root = PathBuf::from(format!("/proc/self/fd/{}", handle.as_raw_fd()));
        handle
            .try_lock()
            .map_err(|_| "runtime directory is already in use")?;
        check_owner(&root)?;
        handle.set_permissions(fs::Permissions::from_mode(0o700))?;
        Ok(Self {
            root,
            _lock: handle,
            owned: Vec::new(),
        })
    }
    pub fn write(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        let path = self.root.join(name);
        let mut tmp = tempfile::NamedTempFile::new_in(&self.root)?;
        tmp.write_all(bytes)?;
        let file = tmp.persist(&path)?;
        self.owned.push((path, file, bytes.to_vec()));
        Ok(())
    }
}
impl Drop for Published {
    fn drop(&mut self) {
        for (path, file, bytes) in self.owned.iter().rev() {
            if let (Ok(saved), Ok(current)) = (file.metadata(), fs::symlink_metadata(path))
                && saved.dev() == current.dev()
                && saved.ino() == current.ino()
                && fs::read(path).is_ok_and(|data| data == *bytes)
            {
                let _ = fs::remove_file(path);
            }
        }
    }
}
