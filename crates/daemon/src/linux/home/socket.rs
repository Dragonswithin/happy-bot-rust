//! Home Assistant's websocket API, signed in with an access token, on plain
//! http to this computer only (reference `home_assistant.WebSocketSession`).
//!
//! Home Assistant issues long-lived access tokens and confirms its web server
//! settings only over this API, so `setup` uses it for a Home Assistant that
//! Happy Bot set up itself. The exchange is a handful of text frames: client
//! frames are masked as RFC 6455 requires, server frames are not, and control
//! frames other than close are skipped. Each read and write has `TIMEOUT`, and
//! a frame larger than `MAX_FRAME` is refused. The session owns its socket
//! and closes it when dropped.
use super::super::api::{Fault, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_FRAME: u64 = 8 * 1024 * 1024;

fn closed() -> Fault {
    Fault::failed("Home Assistant closed the connection.")
}
pub(super) fn frame(text: &str, mask: [u8; 4]) -> Vec<u8> {
    let payload = text.as_bytes();
    let mut out = vec![0x81];
    match payload.len() {
        n if n < 126 => out.push(0x80 | n as u8),
        n if n < 65536 => {
            out.push(0x80 | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

pub(super) struct Session {
    stream: TcpStream,
    next: u64,
}
impl Session {
    /// Connect to `url` (`http://127.0.0.1:PORT`) and sign in.
    pub async fn open(url: &str, token: &str) -> Result<Self> {
        let parsed = url::Url::parse(url).map_err(|_| Fault::invalid("Check the address."))?;
        if parsed.scheme() != "http" || !happy_bot_core::loopback(url) {
            return Err(Fault::invalid(
                "Only a Home Assistant on this computer is set up this way.",
            ));
        }
        let host = parsed.host_str().unwrap_or("127.0.0.1").to_owned();
        let port = parsed.port_or_known_default().unwrap_or(80);
        let stream = timeout(TIMEOUT, TcpStream::connect((host.as_str(), port)))
            .await
            .map_err(|_| closed())?
            .map_err(|_| closed())?;
        let mut session = Self { stream, next: 1 };
        let mut key = [0u8; 16];
        getrandom::fill(&mut key).map_err(|_| closed())?;
        let request = format!(
            "GET /api/websocket HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
            STANDARD.encode(key)
        );
        session.write(request.as_bytes()).await?;
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > 16384 {
                return Err(closed());
            }
            head.push(session.byte().await?);
        }
        let first = head.split(|b| *b == b'\n').next().unwrap_or_default();
        if !String::from_utf8_lossy(first).contains(" 101 ") {
            return Err(Fault::failed("Home Assistant did not open its websocket."));
        }
        if session.receive().await?["type"] != "auth_required" {
            return Err(Fault::failed(
                "Home Assistant's websocket answered unexpectedly.",
            ));
        }
        session
            .send(&json!({"type":"auth","access_token":token}))
            .await?;
        if session.receive().await?["type"] != "auth_ok" {
            return Err(Fault::failed("Home Assistant did not accept the sign-in."));
        }
        Ok(session)
    }
    async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        timeout(TIMEOUT, self.stream.write_all(bytes))
            .await
            .map_err(|_| closed())?
            .map_err(|_| closed())
    }
    async fn exact(&mut self, count: usize) -> Result<Vec<u8>> {
        let mut buf = vec![0; count];
        timeout(TIMEOUT, self.stream.read_exact(&mut buf))
            .await
            .map_err(|_| closed())?
            .map_err(|_| closed())?;
        Ok(buf)
    }
    async fn byte(&mut self) -> Result<u8> {
        Ok(self.exact(1).await?[0])
    }
    async fn send(&mut self, message: &Value) -> Result<()> {
        let mut mask = [0u8; 4];
        getrandom::fill(&mut mask).map_err(|_| closed())?;
        self.write(&frame(&message.to_string(), mask)).await
    }
    async fn receive(&mut self) -> Result {
        loop {
            let head = self.exact(2).await?;
            let mut size = u64::from(head[1] & 0x7f);
            if size == 126 {
                size = u64::from(u16::from_be_bytes(self.exact(2).await?.try_into().unwrap()));
            } else if size == 127 {
                size = u64::from_be_bytes(self.exact(8).await?.try_into().unwrap());
            }
            if size > MAX_FRAME {
                return Err(closed());
            }
            let mask = if head[1] & 0x80 != 0 {
                Some(self.exact(4).await?)
            } else {
                None
            };
            let mut payload = self.exact(size as usize).await?;
            if let Some(mask) = mask {
                payload
                    .iter_mut()
                    .enumerate()
                    .for_each(|(i, b)| *b ^= mask[i % 4]);
            }
            match head[0] & 0x0f {
                0x1 => {
                    return serde_json::from_slice(&payload).map_err(|_| closed());
                }
                0x8 => return Err(closed()),
                _ => continue,
            }
        }
    }
    /// Send one command and return its result.
    pub async fn call(&mut self, kind: &str, fields: Value) -> Result {
        let id = self.next;
        self.next += 1;
        let mut message = json!({"id":id,"type":kind});
        if let (Some(target), Value::Object(extra)) = (message.as_object_mut(), fields) {
            target.extend(extra);
        }
        self.send(&message).await?;
        let reply = loop {
            let reply = self.receive().await?;
            if reply["id"] == id && reply["type"] == "result" {
                break reply;
            }
        };
        if reply["success"] != true {
            return Err(Fault::failed(format!(
                "Home Assistant refused {kind}: {}",
                reply["error"]["message"].as_str().unwrap_or_default()
            )));
        }
        Ok(reply["result"].clone())
    }
}

/// A long-lived access token named "Happy Bot". Home Assistant refuses a
/// second token with the same name, so an earlier one is deleted first.
pub(super) async fn long_lived_token(url: &str, access: &str) -> Result<String> {
    let mut session = Session::open(url, access).await?;
    let tokens = session.call("auth/refresh_tokens", json!({})).await?;
    for old in tokens.as_array().into_iter().flatten() {
        if old["type"] == "long_lived_access_token" && old["client_name"] == "Happy Bot" {
            session
                .call(
                    "auth/delete_refresh_token",
                    json!({"refresh_token_id":old["id"]}),
                )
                .await?;
        }
    }
    let token = session
        .call(
            "auth/long_lived_access_token",
            json!({"client_name":"Happy Bot","lifespan":3650}),
        )
        .await?;
    token
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Fault::failed("Home Assistant made no access token."))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frames_are_masked() {
        let f = frame("hi", [1, 2, 3, 4]);
        assert_eq!(f, vec![0x81, 0x82, 1, 2, 3, 4, b'h' ^ 1, b'i' ^ 2]);
        assert_eq!(frame(&"x".repeat(200), [0; 4])[1..4], [0xfe, 0, 200]);
    }
}
