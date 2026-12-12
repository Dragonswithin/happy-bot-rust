//! Shared, descriptor-relative session discovery. The client never infers a port
//! from the runtime path. Disallow links and non-private publications.
use super::uid;
use happy_bot_core::{SCHEMA, SessionState};
use nix::{
    errno::Errno,
    fcntl::{OFlag, openat},
    sys::{signal::kill, stat::Mode},
    unistd::Pid,
};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    net::{Ipv4Addr, SocketAddrV4},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

pub fn open_runtime(root: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_DIRECTORY | nix::libc::O_NOFOLLOW)
        .open(root)?;
    if file.metadata()?.uid() != uid() {
        return Err(io::Error::other("runtime directory has a different owner"));
    }
    Ok(file)
}

pub fn read_session_file(directory: &File, name: &str) -> io::Result<(File, Vec<u8>)> {
    if !matches!(name, "token" | "daemon.json") {
        return Err(io::Error::other("unknown session file"));
    }
    let file = File::from(openat(
        directory,
        name,
        OFlag::O_RDONLY
            | OFlag::O_CLOEXEC
            | OFlag::O_NOFOLLOW
            | OFlag::O_NONBLOCK
            | OFlag::O_NOCTTY,
        Mode::empty(),
    )?);
    let meta = file.metadata()?;
    if !meta.is_file() || meta.uid() != uid() || meta.mode() & 0o777 != 0o600 || meta.nlink() != 1 {
        return Err(io::Error::other("unsafe discovery file"));
    }
    let limit = if name == "token" { 128 } else { 64 * 1024 };
    let mut bytes = Vec::new();
    (&file).take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::other("oversized discovery file"));
    }
    Ok((file, bytes))
}

pub fn pid_alive(pid: u32) -> io::Result<bool> {
    let id = i32::try_from(pid)
        .ok()
        .filter(|v| *v > 0)
        .ok_or_else(|| io::Error::other("invalid session PID"))?;
    // Signal zero checks liveness without delivering a signal or needing /proc.
    match kill(Pid::from_raw(id), None) {
        Ok(()) => Ok(true),
        Err(Errno::ESRCH) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub fn session_address(url: &str) -> io::Result<SocketAddrV4> {
    url.strip_prefix("http://")
        .and_then(|v| v.parse::<SocketAddrV4>().ok())
        .filter(|v| *v.ip() == Ipv4Addr::LOCALHOST && v.port() != 0)
        .ok_or_else(|| io::Error::other("invalid daemon URL"))
}

pub struct Discovery {
    pub state: SessionState,
    pub token: String,
}

impl Discovery {
    pub fn read(root: &Path, configured_url: Option<&str>) -> io::Result<Self> {
        let handle = open_runtime(root)?;
        if handle.metadata()?.mode() & 0o777 != 0o700 {
            return Err(io::Error::other("runtime directory is not private"));
        }
        let (_, bytes) = read_session_file(&handle, "daemon.json")?;
        let state: SessionState =
            serde_json::from_slice(&bytes).map_err(|_| io::Error::other("invalid daemon state"))?;
        if state.schema != SCHEMA || state.uid != uid() || !pid_alive(state.pid)? {
            return Err(io::Error::other("invalid or stale session identity"));
        }
        let endpoint = session_address(&state.base_url)?;
        if let Some(url) = configured_url.filter(|v| !v.is_empty())
            && session_address(url.trim_end_matches('/'))? != endpoint
        {
            return Err(io::Error::other(
                "configured URL does not match this session",
            ));
        }
        let (_, bytes) = read_session_file(&handle, "token")?;
        if bytes.len() != 43
            || !bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(io::Error::other("invalid session token"));
        }
        let token = String::from_utf8(bytes).expect("token is ASCII");
        Ok(Self { state, token })
    }
}
