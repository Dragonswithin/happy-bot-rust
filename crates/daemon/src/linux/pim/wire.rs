//! The byte stream under the mail protocols (`imap`, `smtp`).
//!
//! The reference sends mail only over TLS, implicit ("ssl") or upgraded
//! ("starttls"), with the system's trusted certificates. This build has no
//! direct TLS stream dependency: the rustls stack in the lock file is only
//! reachable through the HTTP clients, and adding `tokio-rustls` as a direct
//! dependency needs the maintainer's approval. Until then `connect` refuses
//! every account with `tls_missing`, before any byte is sent, so a password
//! never crosses the network in plain text.
//!
//! For the protocol tests, `HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK=1` lets the
//! daemon talk plain text to a server on this computer only (127.0.0.1,
//! ::1 or localhost), skipping the TLS step. Nothing else changes.
//!
//! `Wire` reads CRLF lines bounded to `MAX_LINE` and exact byte counts for
//! IMAP literals; every read and write has `TIMEOUT`.
use super::super::api::{Fault, Result};
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    time::timeout,
};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LINE: usize = 1024 * 1024;

pub(super) fn tls_missing() -> Fault {
    Fault::new(
        "unavailable",
        "This Happy Bot build cannot open encrypted mail connections yet, so it did not contact the mail server. Use your mail app until mail support is enabled.",
    )
}
fn plaintext_allowed(host: &str) -> bool {
    std::env::var("HAPPY_BOT_MAIL_PLAINTEXT_LOOPBACK").as_deref() == Ok("1")
        && (host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback()))
}
pub(super) struct Wire {
    stream: BufReader<TcpStream>,
    pub host: String,
}
fn silent(host: &str) -> Fault {
    Fault::new(
        "unavailable",
        format!("The mail server {host} did not answer securely."),
    )
}
impl Wire {
    /// Connect for `security` ("ssl" or "starttls"); see the module header.
    pub async fn connect(host: &str, port: i64, _security: &str) -> Result<Self> {
        if !plaintext_allowed(host) {
            return Err(tls_missing());
        }
        let port =
            u16::try_from(port).map_err(|_| Fault::invalid("Check the mail server port."))?;
        let stream = timeout(TIMEOUT, TcpStream::connect((host, port)))
            .await
            .map_err(|_| silent(host))?
            .map_err(|_| silent(host))?;
        Ok(Self {
            stream: BufReader::new(stream),
            host: host.into(),
        })
    }
    pub async fn line(&mut self) -> Result<String> {
        let mut buf = Vec::new();
        let read = timeout(
            TIMEOUT,
            (&mut self.stream)
                .take(MAX_LINE as u64)
                .read_until(b'\n', &mut buf),
        )
        .await
        .map_err(|_| silent(&self.host))?
        .map_err(|_| silent(&self.host))?;
        if read == 0 || !buf.ends_with(b"\n") {
            return Err(Fault::new(
                "unavailable",
                "The mail server closed the connection.",
            ));
        }
        while buf.last().is_some_and(|b| matches!(b, b'\r' | b'\n')) {
            buf.pop();
        }
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }
    pub async fn exact(&mut self, count: usize) -> Result<Vec<u8>> {
        if count > 64 * 1024 * 1024 {
            return Err(Fault::failed("The message is too large to read."));
        }
        let mut buf = vec![0; count];
        timeout(TIMEOUT, self.stream.read_exact(&mut buf))
            .await
            .map_err(|_| silent(&self.host))?
            .map_err(|_| silent(&self.host))?;
        Ok(buf)
    }
    pub async fn send(&mut self, bytes: &[u8]) -> Result<()> {
        timeout(TIMEOUT, self.stream.get_mut().write_all(bytes))
            .await
            .map_err(|_| silent(&self.host))?
            .map_err(|_| silent(&self.host))
    }
}
