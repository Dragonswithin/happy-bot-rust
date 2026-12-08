//! Linux daemon lifecycle and the two read-only HTTP routes.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use happy_bot_core::{SCHEMA, Settings, error};
use happy_bot_platform::{self as platform, DesktopPlatform, Native};
use serde_json::{Value, json};
use std::{
    env, io,
    net::{Ipv4Addr, TcpListener},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use subtle::ConstantTimeEq;
use tiny_http::{Header, Method, Request, Response, Server};

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

struct Session {
    settings: Settings,
    state: Value,
    token: String,
    hosts: [String; 2],
}
impl Session {
    fn answer(&self, req: &Request) -> (u16, Value) {
        let header = |name: &'static str| {
            req.headers()
                .iter()
                .find(|h| h.field.equiv(name))
                .map(|h| h.value.as_str())
        };
        if req.method() == &Method::Options {
            return (403, error("browser requests are not allowed"));
        }
        if !self
            .hosts
            .iter()
            .any(|h| Some(h.as_str()) == header("Host"))
        {
            return (403, error("forbidden host"));
        }
        if header("Origin").is_some() {
            return (403, error("browser requests are not allowed"));
        }
        let valid = header("Authorization")
            .and_then(|s| s.strip_prefix("Bearer "))
            .is_some_and(|s| bool::from(s.trim().as_bytes().ct_eq(self.token.as_bytes())));
        if !valid {
            return (401, error("missing or invalid token"));
        }
        let path = req.url().split('?').next().unwrap_or("");
        match (req.method(), path) {
            (&Method::Get, "/health") => {
                let mut state = self.state.clone();
                state["root_broker"] = platform::broker();
                (200, self.settings.health(state, &platform::monthly_costs()))
            }
            (&Method::Get, "/settings") => (
                200,
                self.settings.response(
                    Native.folders(&self.settings.value["folders"]),
                    Native.terminals(),
                ),
            ),
            _ => (404, error("unknown endpoint")),
        }
    }
    fn serve(&self, req: Request) -> io::Result<()> {
        let (status, body) = self.answer(&req);
        let response = Response::from_data(serde_json::to_vec(&body)?)
            .with_chunked_threshold(usize::MAX)
            .with_status_code(status)
            .with_header(
                Header::from_bytes("Content-Type", "application/json; charset=utf-8").unwrap(),
            )
            .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
        req.respond(response)
    }
}
fn make_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
fn port() -> Result<u16> {
    let mut host = env::var("HAPPY_BOT_DAEMON_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let mut value = env::var("HAPPY_BOT_DAEMON_PORT").ok();
    let mut foreground = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--foreground" => foreground = true,
            "--host" => host = args.next().ok_or("missing host")?,
            "--port" => value = Some(args.next().ok_or("missing port")?),
            _ => return Err(format!("unknown option: {arg}").into()),
        }
    }
    if !foreground {
        return Err("use --foreground during manual testing".into());
    }
    if host != "127.0.0.1" {
        return Err("only 127.0.0.1 is supported".into());
    }
    match value {
        Some(s) => Ok(s.parse()?),
        None => Ok(platform::default_port()?),
    }
}
pub fn run() -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port()?))?;
    let port = listener.local_addr()?.port();
    let server = Server::from_listener(listener, None)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    ctrlc::set_handler(move || flag.store(true, Ordering::Release))?;
    let mut runtime = crate::runtime::Published::open(platform::runtime_root())?;
    let config = platform::config_root().join(Path::new("happy-bot/config.json"));
    let session = Session {
        settings: Settings::load(&config, &platform::home()),
        state: json!({
            "schema": SCHEMA, "status": "idle",
            "user": platform::username(), "uid": platform::uid(), "pid": std::process::id(),
            "base_url": format!("http://127.0.0.1:{port}"),
            "last_error": "", "last_context_kind": "", "last_activity_at": "",
            "root_broker": platform::broker()
        }),
        token: make_token()?,
        hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
    };
    runtime.write("token", session.token.as_bytes())?;
    runtime.write("daemon.json", &serde_json::to_vec_pretty(&session.state)?)?;
    while !stop.load(Ordering::Acquire) {
        if let Some(request) = server.recv_timeout(Duration::from_millis(100))? {
            // A client closing its popup may disconnect before reading its reply.
            let _ = session.serve(request);
        }
    }
    Ok(())
}
