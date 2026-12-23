//! The computer's side of the person's own relay (docs/RELAY.md of the phone app).
//!
//! One outgoing WebSocket stays open while phone access is on and a relay is set up.
//! When a phone asks for this computer, the relay says so here, and a second WebSocket
//! becomes that phone's pipe. Its bytes go into `listener::serve`, the same code that
//! answers a socket on the home network, so a relay adds no rights and sees only TLS.
//!
//! `run` reconnects by itself, slower after each failure. A lost control connection
//! leaves open pipes alone; switching off, pausing or removing the relay ends them.
use super::{
    Hub,
    away::{Relay, now_relay},
    listener, lock,
    store::Pin,
    tls,
};
use crate::session::{
    Session,
    api::{Fault, Result},
    store as files,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, RequestBuilder, StatusCode, Upgraded, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream},
    task::JoinSet,
    time::{Instant, interval, sleep, timeout},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::client::generate_key,
        handshake::derive_accept_key,
        protocol::{CloseFrame, Role, WebSocketConfig},
    },
};

pub(super) const PROTOCOL: u64 = 1;
const SUBPROTOCOL: &str = "happybot-relay-1";
const PATIENCE: Duration = Duration::from_secs(20);
const PING: Duration = Duration::from_secs(30);
const SILENT: Duration = Duration::from_secs(90);
const SLOWEST: Duration = Duration::from_secs(60);
/// Bytes of one message on a pipe. The contract allows twice as many.
const PIECE: usize = 32 * 1024;
const MAX_PIPES: usize = 64;

pub(super) type Socket = WebSocketStream<Upgraded>;

/// Where the connection to the relay stands, for Settings and the self-check.
#[derive(Clone, PartialEq)]
pub(super) enum State {
    Off,
    Connecting,
    Connected,
    Failed(String),
}

fn unreachable() -> Fault {
    Fault::new("unavailable", "The relay cannot be reached.")
}
/// What a relay's refusal means for the person at the computer.
fn refusal(status: StatusCode, body: &Value) -> Fault {
    let text = match body["code"].as_str().unwrap_or_default() {
        "unknown" => "The relay does not know this setup code. Paste the one that it shows now.",
        "busy" => "The relay is busy. Happy Bot tries again by itself.",
        "full" => "The relay has used up its traffic for today.",
        "away" => "The relay says that this computer is not connected.",
        "setup" => "The relay has no key yet. Finish its setup first.",
        _ => {
            return Fault::new(
                "unavailable",
                format!("The relay answered with an error ({}).", status.as_u16()),
            );
        }
    };
    Fault::new("unavailable", text)
}

impl Relay {
    /// Talks to this relay, and when its code has a pin, to no other server.
    fn client(&self) -> Result<Client> {
        let mut builder = Client::builder()
            .http1_only() // WebSockets need it.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(12));
        if let Some(pin) = &self.pin {
            builder = builder.tls_backend_preconfigured(tls::only(pin)?);
        }
        builder
            .build()
            .map_err(|_| Fault::failed("Could not start the network client."))
    }
    fn get(&self, path: &str) -> Result<RequestBuilder> {
        Ok(self.client()?.get(format!("{}/v1/{path}", self.address())))
    }
    /// The relay's own report. With the owner's key it holds more than for a stranger.
    pub async fn health(&self, key: Option<&[u8; 32]>) -> Result {
        let mut request = self.get("health")?.timeout(PATIENCE);
        if let Some(key) = key {
            request = request.bearer_auth(URL_SAFE_NO_PAD.encode(key));
        }
        let answer = request.send().await.map_err(|e| self.why(&e))?;
        let status = answer.status();
        let body: Value = match answer.bytes().await {
            Ok(bytes) if bytes.len() <= 1 << 20 => {
                serde_json::from_slice(&bytes).unwrap_or_default()
            }
            _ => Value::Null,
        };
        if status != StatusCode::OK {
            return Err(refusal(status, &body));
        }
        if body["relay"] != "happy-bot-relay" {
            return Err(Fault::new(
                "unavailable",
                "Another server answers there, not a Happy Bot relay.",
            ));
        }
        Ok(body)
    }
    fn why(&self, error: &reqwest::Error) -> Fault {
        let mut source: Option<&dyn std::error::Error> = Some(error);
        while let Some(e) = source {
            if e.to_string().contains(tls::OTHER_KEY) {
                return Fault::new(
                    "unavailable",
                    "Another server answers there: its certificate is not the one in the setup code.",
                );
            }
            source = e.source();
        }
        unreachable()
    }
    /// Opens one WebSocket with a key or a ticket.
    pub async fn dial(&self, path: &str, key: &[u8; 32]) -> Result<Socket> {
        let nonce = generate_key();
        let request = self
            .get(path)?
            .bearer_auth(URL_SAFE_NO_PAD.encode(key))
            .header(header::CONNECTION, "Upgrade")
            .header(header::UPGRADE, "websocket")
            .header(header::SEC_WEBSOCKET_VERSION, "13")
            .header(header::SEC_WEBSOCKET_PROTOCOL, SUBPROTOCOL)
            .header(header::SEC_WEBSOCKET_KEY, &nonce);
        let open = async {
            let answer = request.send().await.map_err(|e| self.why(&e))?;
            let status = answer.status();
            if status != StatusCode::SWITCHING_PROTOCOLS {
                let body = answer.json().await.unwrap_or_default();
                return Err(refusal(status, &body));
            }
            let said = |name| {
                answer
                    .headers()
                    .get(name)
                    .and_then(|v: &header::HeaderValue| v.to_str().ok())
            };
            if said(header::SEC_WEBSOCKET_ACCEPT) != Some(&derive_accept_key(nonce.as_bytes()))
                || said(header::SEC_WEBSOCKET_PROTOCOL) != Some(SUBPROTOCOL)
            {
                return Err(Fault::new(
                    "unavailable",
                    "Another server answers there, not a Happy Bot relay.",
                ));
            }
            answer.upgrade().await.map_err(|_| unreachable())
        };
        let stream = timeout(PATIENCE, open).await.map_err(|_| unreachable())??;
        let limits = WebSocketConfig::default()
            .max_message_size(Some(64 * 1024))
            .max_frame_size(Some(64 * 1024));
        Ok(WebSocketStream::from_raw_socket(stream, Role::Client, Some(limits)).await)
    }
}

/// The message that names every phone that may ask for this computer.
pub(super) fn named<'a>(tickets: impl Iterator<Item = &'a [u8; 32]>) -> Message {
    let hashes: BTreeSet<_> = tickets
        .map(|t| URL_SAFE_NO_PAD.encode(Sha256::digest(t)))
        .collect();
    Message::text(json!({"phones":hashes}).to_string())
}
/// The pipe that the relay asks for in a message, if it is that.
pub(super) fn asked(message: &str) -> Option<String> {
    let value: Value = serde_json::from_str(message).ok()?;
    let id = value["open"].as_str()?;
    let plain = !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    plain.then(|| id.to_owned())
}
fn closed(frame: Option<CloseFrame>) -> Fault {
    let text = match frame.map(|f| u16::from(f.code)) {
        Some(4000) => "Another computer uses the relay with the same setup code.",
        Some(4003) => "The relay has used up its traffic for today.",
        _ => "The relay closed the connection.",
    };
    Fault::new("unavailable", text)
}

/// Keeps the connection in step with the switch and the setup until the session ends.
pub(super) async fn run(session: Arc<Session>) {
    let hub = session.phones.clone();
    let mut pipes = JoinSet::new();
    let mut failures = 0;
    loop {
        let mut changes = hub.changes();
        let Some(relay) = now_relay(&hub) else {
            pipes.shutdown().await;
            hub.set_relay_state(State::Off);
            failures = 0;
            if changes.changed().await.is_err() {
                return;
            }
            continue;
        };
        if failures == 0 {
            hub.set_relay_state(State::Connecting);
        }
        tokio::select! {
            why = attend(&session, &relay, &mut pipes, &mut failures) => {
                hub.set_relay_state(State::Failed(why.message));
            }
            () = replaced(&hub, &relay) => {
                pipes.shutdown().await;
                failures = 0;
                continue;
            }
        }
        let pause = Duration::from_secs(1 << failures.min(6)).min(SLOWEST);
        failures += 1;
        tokio::select! {
            () = sleep(pause) => {}
            () = replaced(&hub, &relay) => {
                pipes.shutdown().await;
                failures = 0;
            }
        }
    }
}
/// Waits until this relay is no longer the one to use.
async fn replaced(hub: &Hub, relay: &Arc<Relay>) {
    let mut changes = hub.changes();
    while now_relay(hub).is_some_and(|r| Arc::ptr_eq(&r, relay)) {
        if changes.changed().await.is_err() {
            return;
        }
    }
}

/// Stays connected and opens pipes. Returns why the connection ended.
async fn attend(
    session: &Arc<Session>,
    relay: &Arc<Relay>,
    pipes: &mut JoinSet<()>,
    failures: &mut u32,
) -> Fault {
    let hub = &session.phones;
    let mut socket = match relay.dial("computer", &relay.key).await {
        Ok(socket) => socket,
        Err(why) => return why,
    };
    let mut changes = hub.changes();
    let mut told = None;
    let mut heard = Instant::now();
    let mut tick = interval(PING);
    loop {
        changes.borrow_and_update();
        let phones: Vec<Pin> = hub.book().map_or(vec![], |b| {
            b.phones.iter().map(|p| p.pin).collect::<Vec<_>>()
        });
        if told.as_ref() != Some(&phones) {
            let tickets: Vec<_> = phones.iter().map(|pin| relay.ticket(pin)).collect();
            if socket.send(named(tickets.iter())).await.is_err() {
                return closed(None);
            }
            told = Some(phones);
        }
        tokio::select! {
            message = socket.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    heard = Instant::now();
                    if text.as_str() == "pong" {
                        *failures = 0;
                        hub.set_relay_state(State::Connected);
                    } else if let Some(id) = asked(&text)
                        && pipes.len() < MAX_PIPES
                    {
                        pipes.spawn(pipe(session.clone(), relay.clone(), id));
                    }
                }
                Some(Ok(Message::Close(frame))) => return closed(frame),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return closed(None),
            },
            _ = tick.tick() => {
                if heard.elapsed() > SILENT {
                    return Fault::new("unavailable", "The relay no longer answers.");
                }
                let ping = socket.send(Message::text("ping"));
                if !matches!(timeout(PATIENCE, ping).await, Ok(Ok(()))) {
                    return closed(None);
                }
            }
            _ = changes.changed() => {}
            Some(_) = pipes.join_next() => {}
        }
    }
}

/// One phone's connection through the relay. The relay hears nothing about a failure
/// here: it tells the phone that nobody answered.
async fn pipe(session: Arc<Session>, relay: Arc<Relay>, id: String) {
    let Ok(acceptor) = listener::acceptor(&session.phones) else {
        return;
    };
    let Ok(socket) = relay.dial(&format!("pipe/{id}"), &relay.key).await else {
        return;
    };
    let (ours, theirs) = tokio::io::duplex(2 * PIECE);
    tokio::join!(
        listener::serve(session, acceptor, ours),
        carry(socket, theirs)
    );
}
/// Passes bytes on until either side ends. Dropping `link` tells the other half.
async fn carry(socket: Socket, link: DuplexStream) {
    let (mut out, mut from) = socket.split();
    let (mut read, mut write) = tokio::io::split(link);
    let up = async {
        let mut piece = vec![0; PIECE];
        while let Ok(n @ 1..) = read.read(&mut piece).await {
            let message = Message::binary(piece[..n].to_vec());
            if out.send(message).await.is_err() {
                return;
            }
        }
        let _ = timeout(Duration::from_secs(5), out.close()).await;
    };
    let down = async {
        while let Some(Ok(message)) = from.next().await {
            match message {
                Message::Binary(bytes) if write.write_all(&bytes).await.is_ok() => {}
                Message::Ping(_) | Message::Pong(_) => {}
                _ => return,
            }
        }
    };
    tokio::select! {
        () = up => {}
        () = down => {}
    }
}

impl Hub {
    fn set_relay_state(&self, state: State) {
        let mut held = lock(&self.relay_state);
        if *held != state {
            *held = state;
            drop(held);
            self.changed();
        }
    }
}

/// One step of a test, in the words that Settings shows.
pub(super) struct Step {
    pub name: &'static str,
    pub outcome: Result<String>,
}
/// Everything a relay has to do for this computer, one step after the other, up to the
/// first that fails. It ends with bytes that go through the relay and back.
pub(super) async fn try_out(relay: &Relay) -> Vec<Step> {
    let mut steps = vec![];
    let mut step = |name, outcome: Result<String>| {
        let fine = outcome.is_ok();
        steps.push(Step { name, outcome });
        fine
    };
    let reached = relay.health(None).await.and_then(|report| {
        if report["protocol"] == PROTOCOL {
            Ok(format!(
                "Version {} answers.",
                report["version"].as_str().unwrap_or("unknown")
            ))
        } else {
            Err(Fault::new(
                "unavailable",
                "The relay and Happy Bot have different versions. Update both.",
            ))
        }
    });
    if !step("Reach the relay", reached) {
        return steps;
    }
    let mine = relay.health(Some(&relay.key)).await;
    if !step(
        "Accept this computer",
        mine.map(|_| "The relay knows its owner.".into()),
    ) {
        return steps;
    }
    let stranger = match random() {
        Ok(key) => relay.health(Some(&key)).await,
        Err(e) => Err(e),
    };
    let refused = match stranger {
        Ok(_) => Err(Fault::new(
            "unavailable",
            "The relay let a stranger in. Do not use it.",
        )),
        Err(_) => Ok("Someone without your setup code is turned away.".into()),
    };
    if !step("Refuse a stranger", refused) {
        return steps;
    }
    let trip = match timeout(PATIENCE, round_trip(relay)).await {
        Ok(outcome) => outcome.map(|ms| format!("There and back in {ms} ms.")),
        Err(_) => Err(Fault::new(
            "unavailable",
            "The relay did not pass anything on.",
        )),
    };
    step("Pass data on", trip);
    steps
}
fn random() -> Result<[u8; 32]> {
    let mut key = [0; 32];
    getrandom::fill(&mut key).map_err(|_| files::storage())?;
    Ok(key)
}
/// Plays the computer and a phone, and measures one exchange in milliseconds. It takes
/// the computer's place for a moment; `run` takes it back.
async fn round_trip(relay: &Relay) -> Result<u128> {
    let gone = || Fault::new("unavailable", "The relay did not pass anything on.");
    let ticket = random()?;
    let mut computer = relay.dial("computer", &relay.key).await?;
    for message in [named([&ticket].into_iter()), Message::text("ping")] {
        computer.send(message).await.map_err(|_| gone())?;
    }
    let mut next = async || match computer.next().await {
        Some(Ok(Message::Text(text))) => Ok(text.to_string()),
        _ => Err(gone()),
    };
    if next().await? != "pong" {
        return Err(gone());
    }
    let mut phone = relay.dial("phone", &ticket).await?;
    let id = asked(&next().await?).ok_or_else(gone)?;
    let mut end = relay.dial(&format!("pipe/{id}"), &relay.key).await?;
    let sent = Message::binary([random()?, random()?].concat());
    let began = Instant::now();
    for (from, to) in [(0, 1), (1, 0)] {
        let both = [&mut phone, &mut end];
        both[from].send(sent.clone()).await.map_err(|_| gone())?;
        match both[to].next().await {
            Some(Ok(got)) if got == sent => {}
            _ => return Err(gone()),
        }
    }
    let took = began.elapsed().as_millis().max(1);
    for socket in [&mut phone, &mut end, &mut computer] {
        let _ = timeout(Duration::from_secs(2), socket.close(None)).await;
    }
    Ok(took)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_pipe_name_is_taken() {
        assert_eq!(asked(r#"{"open":"A1-b"}"#).as_deref(), Some("A1-b"));
        for bad in [
            "pong",
            "{}",
            r#"{"open":""}"#,
            r#"{"open":"../computer"}"#,
            r#"{"open":"a?b"}"#,
            r#"{"open":7}"#,
        ] {
            assert_eq!(asked(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_relay_learns_hashes_only() {
        let ticket = [7; 32];
        let Message::Text(said) = named([&ticket].into_iter()) else {
            panic!("the list is text");
        };
        assert!(!said.contains(&URL_SAFE_NO_PAD.encode(ticket)));
        assert!(said.contains(&URL_SAFE_NO_PAD.encode(Sha256::digest(ticket))));
    }
}
