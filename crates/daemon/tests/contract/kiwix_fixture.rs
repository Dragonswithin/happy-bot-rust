//! A loopback stand-in for download.kiwix.org for the offline library
//! contract tests (`library.rs`).
//!
//! `Kiwix::start` serves on 127.0.0.1 from its own threads, one connection
//! per request: `/zim/<folder>/` is a listing in Kiwix's format naming every
//! published `.zim` file with its size rounded up to KiB (the same files for
//! every folder), and each published file answers GET, HEAD and an open-ended
//! `Range: bytes=N-`, with `<name>.sha256` beside it. `publish` adds or
//! replaces a file and its checksum, which may be deliberately wrong. Nothing
//! here contacts any other host.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::BufRead,
    net::TcpListener,
    sync::{Arc, Mutex},
};

/// A loopback stand-in for download.kiwix.org: `/zim/<folder>/` listings and
/// files with HEAD, Range and `.sha256`.
#[derive(Clone, Default)]
pub struct Kiwix(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);
impl Kiwix {
    pub fn start() -> (Self, String) {
        let kiwix = Self::default();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/zim", listener.local_addr().unwrap());
        let files = kiwix.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let files = files.clone();
                thread::spawn(move || files.serve(stream));
            }
        });
        (kiwix, base)
    }
    pub fn publish(&self, name: &str, data: &[u8], digest: Option<&str>) {
        let sum = digest.map_or_else(|| hex(&Sha256::digest(data)), str::to_owned);
        let mut files = self.0.lock().unwrap();
        files.insert(format!("/zim/other/{name}"), data.to_vec());
        files.insert(
            format!("/zim/other/{name}.sha256"),
            format!("{sum}  {name}\n").into_bytes(),
        );
    }
    fn listing(&self) -> String {
        let files = self.0.lock().unwrap();
        files
            .iter()
            .filter(|(k, _)| k.ends_with(".zim"))
            .map(|(k, v)| {
                let name = k.rsplit('/').next().unwrap();
                format!(
                    "<a href=\"{name}\">{name}</a>  2026-10-21 01:00  {}K\n",
                    v.len().div_ceil(1024)
                )
            })
            .collect()
    }
    fn serve(&self, mut stream: TcpStream) {
        let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut parts = line.split_whitespace();
        let (method, path) = (
            parts.next().unwrap_or("").to_owned(),
            parts.next().unwrap_or("").to_owned(),
        );
        let mut range = None;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
                break;
            }
            if let Some(v) = header.to_ascii_lowercase().strip_prefix("range: bytes=") {
                range = v
                    .trim()
                    .split('-')
                    .next()
                    .and_then(|n| n.parse::<usize>().ok());
            }
        }
        let body = if path.ends_with('/') {
            Some(self.listing().into_bytes())
        } else {
            self.0.lock().unwrap().get(&path).cloned()
        };
        let Some(body) = body else {
            let _ = write!(
                stream,
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return;
        };
        let total = body.len();
        let (status, part, extra) = match range {
            Some(start) => (
                "206 Partial Content",
                &body[start.min(total)..],
                format!(
                    "Content-Range: bytes {start}-{}/{total}\r\n",
                    total.saturating_sub(1)
                ),
            ),
            None => ("200 OK", &body[..], String::new()),
        };
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
            part.len()
        );
        if method != "HEAD" {
            let _ = stream.write_all(part);
        }
    }
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
