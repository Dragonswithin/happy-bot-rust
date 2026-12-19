//! Loopback fixtures and fake programs for the optional-service contracts
//! (`home`, `photos`, `office`, `services`).
//!
//! `Server` is a tiny HTTP/1.1 server on an ephemeral 127.0.0.1 port that
//! answers every request with a test-supplied handler and records each
//! request (method, path with query, headers in lower case, body). It serves
//! until the test drops it; each connection is handled on its own thread and
//! closed after one response. `program` writes an executable shell script
//! into the daemon's private `bin` (the only directory on its `PATH`), so
//! `systemctl`, `podman` and office launchers are fakes that log their
//! arguments under the test root and never reach the real session.
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}
pub type Reply = (u16, &'static str, Vec<u8>);
pub struct Server {
    pub url: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}
impl Server {
    pub fn start(handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        let handler = Arc::new(handler);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (log, handler) = (log.clone(), handler.clone());
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line.is_empty() {
                        return;
                    }
                    let mut parts = line.split_whitespace();
                    let method = parts.next().unwrap_or_default().to_owned();
                    let path = parts.next().unwrap_or_default().to_owned();
                    let mut headers = BTreeMap::new();
                    loop {
                        let mut h = String::new();
                        if reader.read_line(&mut h).is_err() || h.trim().is_empty() {
                            break;
                        }
                        if let Some((k, v)) = h.split_once(':') {
                            headers.insert(k.trim().to_lowercase(), v.trim().to_owned());
                        }
                    }
                    let size = headers
                        .get("content-length")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    let mut body = vec![0; size];
                    reader.read_exact(&mut body).unwrap();
                    let request = Seen {
                        method,
                        path,
                        headers,
                        body,
                    };
                    let (status, kind, data) = handler(&request);
                    log.lock().unwrap().push(request);
                    let mut stream = stream;
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = stream.write_all(&data);
                });
            }
        });
        Self { url, seen }
    }
    pub fn paths(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| format!("{} {}", s.method, s.path))
            .collect()
    }
}
pub fn json(status: u16, value: serde_json::Value) -> Reply {
    (status, "application/json", value.to_string().into_bytes())
}
/// An executable script named `name` in the daemon's `bin`.
pub fn program(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
}
/// A fake `systemctl` that logs each call to `<root>/systemctl.log` and
/// reports units listed in `<root>/active` as running.
pub fn systemctl(root: &Path) {
    let log = root.join("systemctl.log");
    let active = root.join("active");
    program(
        root,
        "systemctl",
        &format!(
            "echo \"$*\" >> '{}'\nif [ \"$2\" = is-active ]; then\n while read -r u; do [ \"$u\" = \"$4\" ] && exit 0; done < '{}'\n exit 3\nfi\nexit 0",
            log.display(),
            active.display()
        ),
    );
}
pub fn log(root: &Path, name: &str) -> String {
    fs::read_to_string(root.join(name)).unwrap_or_default()
}
