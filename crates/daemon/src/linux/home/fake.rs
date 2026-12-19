//! A scripted fake Home Assistant for the onboarding unit tests: plain HTTP
//! onboarding and token endpoints plus the websocket API, on one loopback
//! listener. Each connection serves one request; a websocket upgrade keeps
//! its connection and answers commands until the client closes it. The fake
//! records every command type so tests can check the exact sequence.
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};

pub(super) struct Fake {
    pub url: String,
    pub log: Arc<Mutex<Vec<String>>>,
}
async fn send(stream: &mut TcpStream, v: Value) {
    let text = v.to_string();
    let mut out = vec![0x81];
    if text.len() < 126 {
        out.push(text.len() as u8);
    } else {
        out.push(126);
        out.extend_from_slice(&(text.len() as u16).to_be_bytes());
    }
    out.extend_from_slice(text.as_bytes());
    stream.write_all(&out).await.unwrap();
}
async fn receive(stream: &mut TcpStream) -> Option<Value> {
    let mut head = [0u8; 2];
    stream.read_exact(&mut head).await.ok()?;
    let mut size = usize::from(head[1] & 0x7f);
    if size == 126 {
        let mut ext = [0u8; 2];
        stream.read_exact(&mut ext).await.ok()?;
        size = usize::from(u16::from_be_bytes(ext));
    }
    let mut mask = [0u8; 4];
    stream.read_exact(&mut mask).await.ok()?;
    let mut data = vec![0; size];
    stream.read_exact(&mut data).await.ok()?;
    data.iter_mut()
        .enumerate()
        .for_each(|(i, b)| *b ^= mask[i % 4]);
    serde_json::from_slice(&data).ok()
}
async fn serve(stream: TcpStream, log: Arc<Mutex<Vec<String>>>, stable: Value) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    let mut size = 0;
    let mut upgrade = false;
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).await.unwrap();
        if h.trim().is_empty() {
            break;
        }
        let lower = h.to_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            size = v.trim().parse().unwrap();
        }
        upgrade |= lower.starts_with("upgrade: websocket");
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body).await.unwrap();
    let mut stream = reader.into_inner();
    let path = line
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    log.lock().unwrap().push(path.clone());
    if upgrade {
        stream
            .write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n")
            .await
            .unwrap();
        send(&mut stream, json!({"type":"auth_required"})).await;
        let auth = receive(&mut stream).await.unwrap();
        assert_eq!(auth["access_token"], "ACCESS");
        send(&mut stream, json!({"type":"auth_ok"})).await;
        while let Some(cmd) = receive(&mut stream).await {
            let kind = cmd["type"].as_str().unwrap().to_owned();
            log.lock().unwrap().push(kind.clone());
            let result = match kind.as_str() {
                "http/config" => {
                    json!({"stable":stable,"active_config_type":"pending","pending":{"server_host":["127.0.0.1"],"server_port":stable["server_port"]}})
                }
                "auth/refresh_tokens" => {
                    json!([{"id":"old","type":"long_lived_access_token","client_name":"Happy Bot"}])
                }
                "auth/long_lived_access_token" => json!("LONG-LIVED"),
                _ => Value::Null,
            };
            send(
                &mut stream,
                json!({"id":cmd["id"],"type":"result","success":true,"result":result}),
            )
            .await;
        }
        return;
    }
    let reply = match path.as_str() {
        "/api/onboarding" => json!([{"step":"user","done":false},{"step":"core_config","done":false},{"step":"analytics","done":false},{"step":"integration","done":false}]),
        "/api/onboarding/users" => {
            let v: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(v["password"], "a long password");
            json!({"auth_code":"CODE"})
        }
        "/auth/token" => {
            assert!(String::from_utf8_lossy(&body).contains("code=CODE"));
            json!({"access_token":"ACCESS"})
        }
        _ => json!({}),
    }
    .to_string();
    let _ = stream
        .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).as_bytes())
        .await;
}
impl Fake {
    /// `stable` is the confirmed web server setting the fake reports.
    pub async fn start(stable: Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut stable = stable;
        if stable.is_object() {
            stable["server_port"] = port.into();
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let seen = log.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, seen.clone(), stable.clone()));
            }
        });
        Self {
            url: format!("http://127.0.0.1:{port}"),
            log,
        }
    }
}
