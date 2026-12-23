//! Reaching the computer through the person's own relay, and through an own address.
//!
//! `FakeRelay` is a small relay written from the contract (docs/RELAY.md of the phone
//! app). With `HAPPY_BOT_RELAY` set to the real program, the same tests run against that
//! one instead. `Bridge` lets `FakePhone`, which speaks over a plain socket, go through
//! a relay with its ticket.
use super::{phone_fixture::*, *};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream as Socket,
    runtime::Runtime,
    sync::oneshot,
};
use tokio_tungstenite::{
    WebSocketStream, accept_hdr_async, client_async,
    tungstenite::{
        Message,
        client::IntoClientRequest,
        handshake::server::{ErrorResponse, Request, Response},
        http::StatusCode,
    },
};

const SUBPROTOCOL: &str = "happybot-relay-1";
type Ws = WebSocketStream<Socket>;

#[derive(Default)]
struct Meeting {
    phones: Option<BTreeSet<String>>,
    computer: Option<SplitSink<Ws, Message>>,
    waiting: BTreeMap<String, oneshot::Sender<Ws>>,
    open: usize,
    /// Which connection of the computer is the newest one.
    turn: usize,
}
type Shared = Arc<Mutex<Meeting>>;

enum Kind {
    Fake {
        runtime: Option<Runtime>,
        state: Shared,
    },
    Real {
        program: String,
        home: TempDir,
        child: Child,
    },
}
/// A relay on this computer that can be stopped and started again.
struct TestRelay {
    port: u16,
    code: String,
    kind: Kind,
}
impl TestRelay {
    fn start() -> Self {
        let port = free_port();
        if let Ok(program) = std::env::var("HAPPY_BOT_RELAY") {
            let home = tempfile::tempdir().unwrap();
            let child = serve_real(&program, &home, port);
            let shown = Command::new(&program)
                .args(["code", "-home", home.path().to_str().unwrap()])
                .args(["-address", &format!("127.0.0.1:{port}")])
                .output()
                .unwrap();
            let code = String::from_utf8(shown.stdout).unwrap().trim().to_owned();
            assert!(code.contains("&p="), "{:?}", shown.stderr);
            return Self {
                port,
                code,
                kind: Kind::Real {
                    program,
                    home,
                    child,
                },
            };
        }
        let key = [9; 32];
        let state = Shared::default();
        Self {
            port,
            code: format!("http://127.0.0.1:{port}/#v=1&k={}", b64(&key)),
            kind: Kind::Fake {
                runtime: Some(serve_fake(state.clone(), key, port)),
                state,
            },
        }
    }
    fn stop(&mut self) {
        match &mut self.kind {
            Kind::Fake { runtime, state } => {
                runtime.take().unwrap().shutdown_background();
                *state.lock().unwrap() = Meeting::default();
            }
            Kind::Real { child, .. } => {
                child.kill().unwrap();
                child.wait().unwrap();
            }
        }
    }
    fn again(&mut self) {
        match &mut self.kind {
            Kind::Fake { runtime, state } => {
                *runtime = Some(serve_fake(state.clone(), [9; 32], self.port));
            }
            Kind::Real {
                program,
                home,
                child,
            } => *child = serve_real(program, home, self.port),
        }
    }
}
impl Drop for TestRelay {
    fn drop(&mut self) {
        if let Kind::Real { child, .. } = &mut self.kind {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
fn serve_real(program: &str, home: &TempDir, port: u16) -> Child {
    let child = Command::new(program)
        .args(["serve", "-home", home.path().to_str().unwrap()])
        .args(["-listen", &format!("127.0.0.1:{port}")])
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < end, "the relay did not start");
        thread::sleep(Duration::from_millis(20));
    }
    child
}
fn serve_fake(state: Shared, key: [u8; 32], port: u16) -> Runtime {
    let runtime = Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind(("127.0.0.1", port)))
        .unwrap();
    runtime.spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(meet(state.clone(), key, socket));
        }
    });
    runtime
}
fn answer(status: u16, body: Value) -> ErrorResponse {
    let mut response = ErrorResponse::new(Some(body.to_string()));
    *response.status_mut() = StatusCode::from_u16(status).unwrap();
    response
}
/// One connection to the fake relay, from its first line to its end.
async fn meet(state: Shared, key: [u8; 32], mut socket: Socket) {
    // The health report is an ordinary answer. Only a WebSocket goes on from here.
    let mut head = [0; 4096];
    let n = socket.peek(&mut head).await.unwrap_or_default();
    let head = String::from_utf8_lossy(&head[..n]).into_owned();
    if head.starts_with("GET /v1/health ") {
        let known = head.contains(&b64(&key)) || !head.contains("Bearer ");
        let (status, body) = if known {
            let report = json!({"ok":true,"relay":"happy-bot-relay","version":"fake","protocol":1});
            ("200 OK", report)
        } else {
            ("401 Unauthorized", json!({"code":"unknown"}))
        };
        let body = body.to_string();
        let length = body.len();
        let text = format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {length}\r\n\r\n{body}"
        );
        let _ = socket.read(&mut [0; 4096]).await;
        let _ = socket.write_all(text.as_bytes()).await;
        return;
    }
    let mut path = String::new();
    let mut shown = String::new();
    let judge = |request: &Request, mut response: Response| {
        path = request.uri().path().to_owned();
        let bearer = request.headers().get("authorization");
        let bearer = bearer.map(|v| v.to_str().unwrap().trim_start_matches("Bearer "));
        let owner = bearer == Some(b64(&key).as_str());
        let mut now = state.lock().unwrap();
        if path == "/v1/phone" {
            shown = b64(&Sha256::digest(
                URL_SAFE_NO_PAD.decode(bearer.unwrap()).unwrap(),
            ));
            if now.phones.as_ref().is_some_and(|p| !p.contains(&shown)) {
                return Err(answer(401, json!({"code":"unknown"})));
            }
            if now.computer.is_none() || now.phones.is_none() {
                return Err(answer(503, json!({"code":"away"})));
            }
        } else if !owner {
            return Err(answer(401, json!({"code":"unknown"})));
        }
        now.open += 1;
        response
            .headers_mut()
            .insert("sec-websocket-protocol", SUBPROTOCOL.parse().unwrap());
        Ok(response)
    };
    let Ok(ws) = accept_hdr_async(socket, judge).await else {
        return;
    };
    match path.as_str() {
        "/v1/computer" => {
            let (sink, mut from) = ws.split();
            let turn = {
                let mut now = state.lock().unwrap();
                now.computer = Some(sink);
                now.turn += 1;
                now.turn
            };
            while let Some(Ok(Message::Text(text))) = from.next().await {
                if text == "ping" {
                    tell(&state, "pong").await;
                    continue;
                }
                let said: Value = serde_json::from_str(&text).unwrap();
                let phones: BTreeSet<String> =
                    serde_json::from_value(said["phones"].clone()).unwrap();
                state.lock().unwrap().phones = Some(phones);
            }
            let mut now = state.lock().unwrap();
            if now.turn == turn {
                now.computer = None;
            }
        }
        "/v1/phone" => {
            let id = format!("pipe-{}", state.lock().unwrap().open);
            let (give, take) = oneshot::channel();
            state.lock().unwrap().waiting.insert(id.clone(), give);
            tell(&state, &json!({"open":id}).to_string()).await;
            if let Ok(computer) = take.await {
                let (mut a, mut b) = (ws.split(), computer.split());
                loop {
                    tokio::select! {
                        got = a.1.next() => match got {
                            Some(Ok(m @ Message::Binary(_))) => b.0.send(m).await.unwrap(),
                            _ => break,
                        },
                        got = b.1.next() => match got {
                            Some(Ok(m @ Message::Binary(_))) => a.0.send(m).await.unwrap(),
                            _ => break,
                        },
                        () = tokio::time::sleep(Duration::from_millis(50)) => {
                            let now = state.lock().unwrap();
                            if now.phones.as_ref().is_some_and(|p| !p.contains(&shown)) { break }
                        }
                    }
                }
            }
        }
        _ => {
            let id = path.trim_start_matches("/v1/pipe/");
            let give = state.lock().unwrap().waiting.remove(id).unwrap();
            let _ = give.send(ws);
        }
    }
}
async fn tell(state: &Shared, text: &str) {
    let sink = state.lock().unwrap().computer.take();
    if let Some(mut sink) = sink {
        let _ = sink.send(Message::text(text)).await;
        state.lock().unwrap().computer.get_or_insert(sink);
    }
}

/// A local port that leads through the relay, for one ticket.
struct Bridge {
    port: u16,
    refused: Arc<AtomicBool>,
    _runtime: Runtime,
}
impl Bridge {
    fn new(relay: &Value) -> Self {
        let address = relay["address"].as_str().unwrap().to_owned();
        let ticket = relay["ticket"].as_str().unwrap().to_owned();
        let pin = relay["pin"].as_str().map(unb64);
        let runtime = Runtime::new().unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let refused = Arc::new(AtomicBool::new(false));
        let flag = refused.clone();
        runtime.spawn(async move {
            while let Ok((local, _)) = listener.accept().await {
                let (address, ticket, flag) = (address.clone(), ticket.clone(), flag.clone());
                tokio::spawn(async move {
                    let (secure, rest) = address.split_once("://").unwrap();
                    let socket = Socket::connect(rest).await.unwrap();
                    let mut request = format!("ws://{rest}/v1/phone")
                        .into_client_request()
                        .unwrap();
                    let headers = request.headers_mut();
                    headers.insert("authorization", format!("Bearer {ticket}").parse().unwrap());
                    headers.insert("sec-websocket-protocol", SUBPROTOCOL.parse().unwrap());
                    if secure == "https" {
                        let tls = pinned(pin.unwrap()).connect("relay".try_into().unwrap(), socket);
                        match client_async(request, tls.await.unwrap()).await {
                            Ok((ws, _)) => join(local, ws).await,
                            Err(_) => flag.store(true, Ordering::Relaxed),
                        }
                    } else {
                        match client_async(request, socket).await {
                            Ok((ws, _)) => join(local, ws).await,
                            Err(_) => flag.store(true, Ordering::Relaxed),
                        }
                    }
                });
            }
        });
        Self {
            port,
            refused,
            _runtime: runtime,
        }
    }
}
async fn join<S>(mut local: Socket, ws: WebSocketStream<S>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (mut out, mut from) = ws.split();
    let mut piece = vec![0; 8192];
    loop {
        tokio::select! {
            read = local.read(&mut piece) => match read {
                Ok(n @ 1..) => { let _ = out.send(Message::binary(piece[..n].to_vec())).await; }
                _ => { let _ = out.close().await; return }
            },
            got = from.next() => match got {
                Some(Ok(Message::Binary(bytes))) => { let _ = local.write_all(&bytes).await; }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return,
            }
        }
    }
}

fn state(view: &Value) -> &str {
    view["away"]["relay"]["state"].as_str().unwrap_or("none")
}
fn connected(d: &Daemon) -> Value {
    phones_until(d, |v| state(v) == "connected")
}
fn setup(d: &Daemon, relay: &TestRelay) {
    let view = d.post("/phones/relay", json!({"code":relay.code}), 200);
    assert_eq!(view["test"]["ok"], true, "{}", view["test"]);
    assert_eq!(view["test"]["steps"].as_array().unwrap().len(), 4);
    connected(d);
}

#[test]
fn a_relay_is_kept_only_after_every_step_worked() {
    let d = phone_daemon(json!({}));
    switch_on(&d);
    let mut relay = TestRelay::start();
    d.post("/phones/relay", json!({"code":"https://example.org"}), 400);
    d.post("/phones/relay", json!({}), 404);
    // Another key: the relay answers and turns this computer away.
    let (front, _) = relay.code.split_once("k=").unwrap();
    let pin = relay
        .code
        .split_once("&p=")
        .map_or(String::new(), |(_, p)| format!("&p={p}"));
    let wrong = format!("{front}k={}{pin}", b64(&[3; 32]));
    let view = d.post("/phones/relay", json!({"code":wrong}), 200);
    let steps = view["test"]["steps"].as_array().unwrap();
    assert_eq!(
        (steps.len(), &steps[0]["ok"], &steps[1]["ok"]),
        (2, &json!(true), &json!(false))
    );
    assert_eq!(view["away"]["relay"], Value::Null);
    if !pin.is_empty() {
        let other = format!(
            "{}&p={}",
            relay.code.split_once("&p=").unwrap().0,
            b64(&[3; 32])
        );
        let view = d.post("/phones/relay", json!({"code":other}), 200);
        assert!(
            view["test"]["steps"][0]["detail"]
                .as_str()
                .unwrap()
                .contains("Another server")
        );
    }
    setup(&d, &relay);
    let key = relay.code.split_once("k=").unwrap().1.get(..43).unwrap();
    for path in ["/phones", "/check", "/export", "/health"] {
        assert!(
            !d.get(path).to_string().contains(key),
            "{path} holds the relay's key"
        );
    }
    let file = d.root.path().join("data/happy-bot/phones/relay.json");
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let row = |d: &Daemon| {
        let report = d.get("/check");
        let rows = report["checks"].as_array().unwrap().clone();
        rows.into_iter().find(|r| r["name"] == "Relay for phones")
    };
    assert_eq!(row(&d).unwrap()["ok"], true);
    // Testing what is set up changes nothing about it.
    let view = d.post("/phones/relay", json!({}), 200);
    assert_eq!(view["test"]["ok"], true);
    relay.stop();
    let view = d.post("/phones/relay", json!({}), 200);
    assert_eq!(
        (&view["test"]["ok"], view["away"]["relay"].is_null()),
        (&json!(false), false)
    );
    phones_until(&d, |v| state(v) == "failed");
    assert_eq!(row(&d).unwrap()["ok"], false);
    d.post("/phones/relay/remove", json!({}), 200);
    assert_eq!(d.get("/phones")["away"]["relay"], Value::Null);
    assert!(!file.exists() && row(&d).is_none());
}

#[test]
fn a_paired_phone_comes_in_through_the_relay_and_nobody_else() {
    let d = phone_daemon(json!({}));
    let port = switch_on(&d);
    let mut phone = paired(&d, json!({}));
    assert_eq!(
        phone.get("/v1/status")["away"],
        json!({"address":"","relay":null})
    );
    let mut relay = TestRelay::start();
    setup(&d, &relay);
    let away = phone.get("/v1/status")["away"]["relay"].clone();
    assert!(
        !away
            .to_string()
            .contains(relay.code.split_once("k=").unwrap().1.get(..43).unwrap())
    );
    let bridge = Bridge::new(&away);
    phone.port = bridge.port;
    assert_eq!(phone.get("/v1/status")["phone"], "Test phone");
    assert!(
        !phone.get("/v1/search?q=harbour")["hits"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // The way in changes nothing about who is let in: another key ends in the handshake.
    let mut stranger = FakePhone::new(bridge.port);
    stranger.computer = phone.computer;
    assert!(
        stranger.get_refused(),
        "a stranger with a stolen ticket was let in"
    );
    // A ticket that belongs to nobody does not even reach this computer.
    let mut forged = away.clone();
    forged["ticket"] = b64(&[5; 32]).into();
    let nobody = Bridge::new(&forged);
    phone.port = nobody.port;
    assert!(phone.connect().is_err() && nobody.refused.load(Ordering::Relaxed));
    // Without the relay the way at home stays open, and later both sides find back.
    relay.stop();
    phone.port = port;
    assert_eq!(phone.get("/v1/status")["phone"], "Test phone");
    relay.again();
    connected(&d);
    phone.port = bridge.port;
    assert_eq!(phone.get("/v1/status")["phone"], "Test phone");
    // Paused means that nothing comes in this way either.
    d.post("/phones", json!({"pause_minutes":-1}), 200);
    phones_until(&d, |v| state(v) == "off");
    assert!(phone.connect().is_err());
    d.post("/phones", json!({"pause_minutes":0}), 200);
    connected(&d);
    let (mut open, _) = phone.connect().unwrap();
    let id = d.get("/phones")["phones"][0]["id"].clone();
    d.post("/phones/remove", json!({"id":id}), 200);
    let mut rest = vec![];
    let _ = std::io::Read::read_to_end(&mut open, &mut rest);
    assert!(rest.is_empty(), "the open connection ended");
    assert!(phone.connect().is_err());
}

#[test]
fn an_own_address_is_tested_and_told_to_phones() {
    let d = phone_daemon(json!({}));
    let port = switch_on(&d);
    let phone = paired(&d, json!({}));
    let view = d.post("/phones/address", json!({"address":"127.0.0.1"}), 200);
    assert_eq!(
        (&view["test"]["ok"], &view["away"]["address"]),
        (&json!(true), &json!("127.0.0.1"))
    );
    assert_eq!(phone.get("/v1/status")["away"]["address"], "127.0.0.1");
    // Something else that answers there is not this computer.
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let there = format!("127.0.0.1:{}", other.local_addr().unwrap().port());
    thread::spawn(move || drop(other.accept()));
    let view = d.post("/phones/address", json!({"address":there}), 200);
    let steps = &view["test"]["steps"];
    assert_eq!(
        (&steps[0]["ok"], &steps[1]["ok"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(view["away"]["address"], "127.0.0.1", "what worked is kept");
    let nowhere = format!("127.0.0.1:{}", free_port());
    let view = d.post(
        "/phones/address",
        json!({"address":nowhere,"anyway":true}),
        200,
    );
    assert_eq!(
        (&view["test"]["ok"], &view["away"]["address"]),
        (&json!(false), &json!(nowhere))
    );
    d.post("/phones/address", json!({"address":"https://x.org/"}), 400);
    let view = d.post("/phones/address", json!({"address":""}), 200);
    assert_eq!(view["away"]["address"], "");
    assert_eq!(phone.port, port);
}
