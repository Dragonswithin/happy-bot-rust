//! A phone made of nothing but the link contract, for the phone access tests.
//!
//! `FakePhone` holds its own key and the computer's pin, speaks TLS 1.3 with a
//! client certificate over a real socket and pairs with the steps of the contract.
//! It shares no code with `session/phone`, so a mistake there cannot hide here.
//! `phone_daemon` starts an isolated daemon without Avahi: `DBUS_SYSTEM_BUS_ADDRESS`
//! points at nothing, so no test is ever announced on the real network.
use super::*;
use aws_lc_rs::hmac;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256, PublicKeyData};
use sha2::{Digest, Sha256};
use std::{
    io::BufRead,
    sync::{Arc, Mutex},
};
use tokio_rustls::rustls::{
    self, ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{aws_lc_rs::default_provider, verify_tls13_signature},
    pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime},
    server::ParsedCertificate,
};

pub type Secure = StreamOwned<ClientConnection, TcpStream>;

/// Accepts one pin, or any key while `wanted` is empty, and remembers what it saw.
#[derive(Debug, Default)]
struct Pinned {
    wanted: Option<[u8; 32]>,
    seen: Mutex<Option<[u8; 32]>>,
}
impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let parsed = ParsedCertificate::try_from(cert)?;
        let pin: [u8; 32] = Sha256::digest(parsed.subject_public_key_info().as_ref()).into();
        *self.seen.lock().unwrap() = Some(pin);
        if self.wanted.is_some_and(|w| w != pin) {
            return Err(rustls::Error::General("wrong computer".into()));
        }
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        unreachable!("only TLS 1.3 is spoken")
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &default_provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }
}

pub struct FakePhone {
    key: KeyPair,
    pub confirm: KeyPair,
    pub pin: [u8; 32],
    pub computer: Option<[u8; 32]>,
    pub port: u16,
}
pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}
pub fn unb64(text: &str) -> [u8; 32] {
    URL_SAFE_NO_PAD.decode(text).unwrap().try_into().unwrap()
}
/// A client that accepts one server key, whatever its certificate says.
pub fn pinned(pin: [u8; 32]) -> tokio_rustls::TlsConnector {
    let check = Arc::new(Pinned {
        wanted: Some(pin),
        seen: Mutex::default(),
    });
    let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(check)
        .with_no_client_auth();
    Arc::new(config).into()
}
fn key() -> KeyPair {
    KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).unwrap()
}
impl FakePhone {
    pub fn new(port: u16) -> Self {
        let key = key();
        Self {
            pin: Sha256::digest(key.subject_public_key_info()).into(),
            key,
            confirm: self::key(),
            computer: None,
            port,
        }
    }
    /// A finished handshake, or what stopped it. TLS 1.3 reports a refused client
    /// certificate only with the first read, so one is made here.
    pub fn connect(&self) -> Result<(Secure, [u8; 32]), String> {
        let check = Arc::new(Pinned {
            wanted: self.computer,
            seen: Mutex::default(),
        });
        let certificate = CertificateParams::new(vec!["phone".to_owned()])
            .unwrap()
            .self_signed(&self.key)
            .unwrap();
        let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(check.clone())
            .with_client_auth_cert(
                vec![certificate.der().clone()],
                PrivatePkcs8KeyDer::from(self.key.serialized_der().to_vec()).into(),
            )
            .unwrap();
        let mut socket = TcpStream::connect(("127.0.0.1", self.port)).map_err(|e| e.to_string())?;
        socket
            .set_read_timeout(Some(Duration::from_secs(8)))
            .unwrap();
        let mut tls = ClientConnection::new(
            Arc::new(config),
            ServerName::try_from("happybot.link").unwrap(),
        )
        .unwrap();
        while tls.is_handshaking() {
            tls.complete_io(&mut socket).map_err(|e| e.to_string())?;
        }
        let seen = check.seen.lock().unwrap().unwrap();
        Ok((StreamOwned::new(tls, socket), seen))
    }
    /// Whether this phone's key is turned away.
    pub fn get_refused(&self) -> bool {
        self.call("GET", "/v1/status", &Value::Null).is_err()
    }
    /// One request on its own connection.
    pub fn call(&self, method: &str, path: &str, body: &Value) -> Result<(u16, Value), String> {
        let (mut stream, _) = self.connect()?;
        send(&mut stream, method, path, body, "close").map_err(|e| e.to_string())?;
        let (status, _, body) = Self::reply(stream)?;
        let body = String::from_utf8(body).map_err(|e| e.to_string())?;
        Ok((
            status,
            serde_json::from_str(&body).map_err(|e| format!("{e}: {body}"))?,
        ))
    }
    /// Sends plain bytes, or the first `sent` of them before hanging up.
    pub fn bytes(&self, method: &str, path: &str, body: &[u8], sent: usize) -> (u16, Value) {
        let (mut stream, _) = self.connect().unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: happybot.link\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        stream.write_all(&body[..sent.min(body.len())]).unwrap();
        stream.flush().unwrap();
        if sent < body.len() {
            return (0, Value::Null);
        }
        let (status, _, body) = Self::reply(stream).unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }
    /// The status, the headers and the bytes of a call that answers with a file.
    pub fn file(&self, path: &str, body: &Value) -> (u16, String, Vec<u8>) {
        self.raw("POST", path, body)
    }
    /// The same for a call that only reads.
    pub fn fetch(&self, path: &str) -> (u16, String, Vec<u8>) {
        self.raw("GET", path, &Value::Null)
    }
    fn raw(&self, method: &str, path: &str, body: &Value) -> (u16, String, Vec<u8>) {
        let (mut stream, _) = self.connect().unwrap();
        send(&mut stream, method, path, body, "close").unwrap();
        Self::reply(stream).unwrap()
    }
    fn reply(mut stream: Secure) -> Result<(u16, String, Vec<u8>), String> {
        let mut reply = vec![];
        // A closed connection without a TLS goodbye still delivers its bytes.
        if let Err(e) = stream.read_to_end(&mut reply)
            && reply.is_empty()
        {
            return Err(e.to_string());
        }
        let end = reply
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .ok_or("no reply")?;
        let head = String::from_utf8_lossy(&reply[..end]).to_lowercase();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        Ok((status, head, reply[end + 4..].to_vec()))
    }
    pub fn get(&self, path: &str) -> Value {
        let (status, body) = self.call("GET", path, &Value::Null).unwrap();
        assert_eq!(status, 200, "{path}: {body}");
        body
    }
    pub fn post(&self, path: &str, body: Value) -> Value {
        let (status, body) = self.call("POST", path, &body).unwrap();
        assert_eq!(status, 200, "{path}: {body}");
        body
    }
    /// The events of a stream, each with its number. Dropping it hangs up.
    pub fn stream(&self, path: &str) -> impl Iterator<Item = (u64, Value)> + use<> {
        let (mut stream, _) = self.connect().unwrap();
        send(&mut stream, "GET", path, &Value::Null, "close").unwrap();
        let mut lines = std::io::BufReader::new(stream).lines();
        let head = lines.next().unwrap().unwrap();
        assert!(head.contains(" 200 "), "{path}: {head}");
        let mut number = 0;
        std::iter::from_fn(move || {
            loop {
                let line = lines.next()?.ok()?;
                if let Some(n) = line.strip_prefix("id: ") {
                    number = n.trim().parse().unwrap();
                } else if let Some(data) = line.strip_prefix("data: ") {
                    return Some((number, serde_json::from_str(data).unwrap()));
                }
            }
        })
    }
    /// The confirmation that the phone's hardware gives after a fingerprint.
    pub fn confirm(&self, event: &Value, decision: &str) -> String {
        let shown = format!(
            "{}\n{}",
            event["summary"].as_str().unwrap(),
            event["detail"].as_str().unwrap()
        );
        let digest: String = Sha256::digest(shown)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let text = format!(
            "happybot-confirm-v1\n{}\n{decision}\n{digest}",
            event["challenge"].as_str().unwrap()
        );
        b64(&rcgen::SigningKey::sign(&self.confirm, text.as_bytes()).unwrap())
    }
    /// Steps 1 and 2 of the pairing. Returns the check words this side computes.
    pub fn prove(&mut self, code: &str) -> Result<Vec<String>, Value> {
        let (_, seen) = self.connect().map_err(|e| json!(e))?;
        self.computer = Some(seen);
        let (status, start) = self
            .call(
                "POST",
                "/v1/pair/start",
                &json!({"name":"Test phone","model":"Fixture 1"}),
            )
            .map_err(|e| json!(e))?;
        if status != 200 {
            return Err(start);
        }
        let commit = unb64(start["commit"].as_str().unwrap());
        let nonce = [7u8; 32];
        let code: String = code.chars().filter(|c| *c != '-').collect();
        let mut mac = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, code.as_bytes()));
        for part in [
            b"happybot-pair-v1".as_slice(),
            &seen,
            &self.pin,
            &commit,
            &nonce,
        ] {
            mac.update(part);
        }
        let (status, proved) = self
            .call(
                "POST",
                "/v1/pair/prove",
                &json!({"nonce":b64(&nonce),"proof":b64(mac.sign().as_ref()),
                    "confirm_key":b64(&self.confirm.subject_public_key_info())}),
            )
            .map_err(|e| json!(e))?;
        if status != 200 {
            return Err(proved);
        }
        let theirs = unb64(proved["nonce"].as_str().unwrap());
        assert_eq!(<[u8; 32]>::from(Sha256::digest(theirs)), commit);
        let mut hash = Sha256::new();
        for part in [
            b"happybot-words-v1".as_slice(),
            &seen,
            &self.pin,
            &theirs,
            &nonce,
        ] {
            hash.update(part);
        }
        let list: Vec<_> = include_str!("../link/words.txt").lines().collect();
        Ok(hash.finalize()[..4]
            .iter()
            .map(|n| list[*n as usize].to_owned())
            .collect())
    }
}
pub fn send(
    stream: &mut Secure,
    method: &str,
    path: &str,
    body: &Value,
    connection: &str,
) -> std::io::Result<()> {
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: happybot.link\r\nhappy-bot-link: 1\r\nhappy-bot-app: 0.1-test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: {connection}\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}
/// A port that was free a moment ago.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}
/// An isolated daemon with the folder index and some files to find.
pub fn phone_daemon(config: Value) -> Daemon {
    phone_daemon_in(make_root(), config)
}
/// The same on a root that already holds what the test needs.
pub fn phone_daemon_in(root: TempDir, config: Value) -> Daemon {
    phone_daemon_with(root, config, &[])
}
/// The same with more arguments for the daemon, such as `--always-on`.
pub fn phone_daemon_with(root: TempDir, config: Value, more: &[&str]) -> Daemon {
    let home = root.path().join("home");
    fs::create_dir_all(home.join("Documents")).unwrap();
    fs::write(home.join("Documents/Harbour plan.pdf"), "fixture").unwrap();
    fakes::program(
        root.path(),
        "ip",
        r#"echo '[{"ifname":"eth0","addr_info":[{"local":"192.0.2.20"},{"local":"2001:db8::20"},{"local":"2001:db8::99","temporary":true}]},{"ifname":"docker0","addr_info":[{"local":"172.17.0.1"}]},{"ifname":"wg0","addr_info":[{"local":"198.51.100.7"}]}]'"#,
    );
    let mut settings = json!({
        "tool_servers":{"disk":{"command":"/unused/happy-bot","args":["file-index-serve","--index","folders"],"read_only":true}},
        "roles":{"file_search":{"server":"disk","tool":"find_files"}}
    });
    for (key, value) in config.as_object().unwrap() {
        settings[key] = value.clone();
    }
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        settings.to_string(),
    )
    .unwrap();
    start_with(root, more)
}
/// Starts a daemon on a root that a phone fixture used before.
pub fn start_again(root: TempDir) -> Daemon {
    start_with(root, &[])
}
/// The same with more arguments for the daemon.
pub fn start_with(root: TempDir, more: &[&str]) -> Daemon {
    let mut cmd = command(root.path(), "0");
    cmd.args(more)
        .env("HOME", root.path().join("home"))
        .env("XDG_DATA_DIRS", root.path().join("empty"))
        .env(
            "DBUS_SYSTEM_BUS_ADDRESS",
            format!("unix:path={}/no-bus", root.path().display()),
        );
    Daemon::start_command(root, cmd)
}
/// Polls `/phones` until `ready` holds.
pub fn phones_until(d: &Daemon, ready: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        let view = d.get("/phones");
        if ready(&view) {
            return view;
        }
        assert!(Instant::now() < end, "phone access never got there: {view}");
        thread::sleep(Duration::from_millis(20));
    }
}
/// Switches phone access on and returns its port.
pub fn switch_on(d: &Daemon) -> u16 {
    // A test beside this one may take a free port before the daemon does.
    for _ in 0..5 {
        let port = free_port();
        d.post("/phones", json!({"enabled":true,"port":port}), 200);
        let settled =
            |v: &Value| v["port"] == port && (v["state"] == "on" || v["state"] == "failed");
        if phones_until(d, settled)["state"] == "on" {
            return port;
        }
    }
    panic!("no free port for phone access");
}
/// Pairs a new phone with the given permissions, through every step.
pub fn paired(d: &Daemon, permissions: Value) -> FakePhone {
    let port = d.get("/phones")["port"].as_u64().unwrap() as u16;
    let code = d.post("/phones/pair", json!({}), 200)["pairing"]["code"].clone();
    let mut phone = FakePhone::new(port);
    let words = phone.prove(code.as_str().unwrap()).unwrap();
    let asked = d.get("/phones")["pairing"].clone();
    assert_eq!(asked["words"], json!(words));
    d.post(
        "/phones/pair/answer",
        json!({"accept":true,"permissions":permissions}),
        200,
    );
    assert_eq!(phone.get("/v1/pair/wait")["state"], "accepted");
    phone.get("/v1/status");
    phone.post("/v1/pair/keep", json!({}));
    phone
}
