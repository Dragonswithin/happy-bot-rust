//! Find the running session daemon and prove that it belongs to this user.
//!
//! The daemon publishes `daemon.json` and `token` in its session folder. A
//! client never infers a port from the folder's path. `SessionDir` refuses
//! links, other owners and files that others could read, in the way each
//! system allows (`linux/session.rs`, `windows/session.rs`).
use super::{SessionDir, uid};
use happy_bot_core::{SCHEMA, SessionState};
use std::{
    fs::File,
    io::{self, Read},
    net::{Ipv4Addr, SocketAddrV4},
    path::Path,
};

impl SessionDir {
    /// Read one published file completely. Its size is bounded.
    pub fn read(&self, name: &str) -> io::Result<(File, Vec<u8>)> {
        let limit = match name {
            "token" => 128,
            "daemon.json" => 64 * 1024,
            _ => return Err(io::Error::other("unknown session file")),
        };
        let file = self.open_file(name)?;
        let mut bytes = Vec::new();
        (&file).take(limit + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > limit {
            return Err(io::Error::other("oversized discovery file"));
        }
        Ok((file, bytes))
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
        let directory = SessionDir::open(root)?;
        if !directory.is_private()? {
            return Err(io::Error::other("runtime directory is not private"));
        }
        let (published, bytes) = directory.read("daemon.json")?;
        let state: SessionState =
            serde_json::from_slice(&bytes).map_err(|_| io::Error::other("invalid daemon state"))?;
        if state.schema != SCHEMA
            || state.uid != uid()
            || !SessionDir::publisher_alive(state.pid, &published)?
        {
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
        let (_, bytes) = directory.read("token")?;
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
