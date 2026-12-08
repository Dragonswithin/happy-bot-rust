//! Linux daemon lifecycle and the two read-only HTTP routes.
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{Method, Request, Response, StatusCode, header},
    middleware::{self, Next},
    response::IntoResponse,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use happy_bot_core::{SCHEMA, SessionState, Settings, error};
use happy_bot_platform::{self as platform, DesktopPlatform, Native};
use serde::Serialize;
use std::{env, net::Ipv4Addr, path::Path, sync::Arc};
use subtle::ConstantTimeEq;

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

struct Session {
    settings: Settings,
    state: SessionState,
    token: String,
    hosts: [String; 2],
}
fn reply(status: StatusCode, payload: impl Serialize) -> Response<Body> {
    let bytes = serde_json::to_vec(&payload).expect("JSON response serializes");
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::CONTENT_LENGTH, bytes.len())
        .body(Body::from(bytes))
        .expect("static response headers")
}
async fn authorize(
    State(s): State<Arc<Session>>,
    req: Request<Body>,
    next: Next,
) -> axum::response::Response {
    let headers = req.headers();
    let rejected = if req.method() == Method::OPTIONS {
        Some((StatusCode::FORBIDDEN, "browser requests are not allowed"))
    } else if !headers.get(header::HOST).is_some_and(|h| {
        s.hosts
            .iter()
            .any(|allowed| h.as_bytes() == allowed.as_bytes())
    }) {
        Some((StatusCode::FORBIDDEN, "forbidden host"))
    } else if headers.contains_key(header::ORIGIN) {
        Some((StatusCode::FORBIDDEN, "browser requests are not allowed"))
    } else if !headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|v| bool::from(v.trim().as_bytes().ct_eq(s.token.as_bytes())))
    {
        Some((StatusCode::UNAUTHORIZED, "missing or invalid token"))
    } else {
        None
    };
    if let Some((status, msg)) = rejected {
        return reply(status, error(msg));
    }
    next.run(req).await
}

async fn dispatch(State(s): State<Arc<Session>>, req: Request<Body>) -> impl IntoResponse {
    // Desktop discovery and ledger reads can block on user-mounted filesystems.
    let job = match (req.method(), req.uri().path()) {
        (&Method::GET, "/health") => tokio::task::spawn_blocking(move || {
            let mut state = s.state.clone();
            state.root_broker = platform::broker();
            reply(
                StatusCode::OK,
                s.settings.health(state, &platform::monthly_costs()),
            )
        }),
        (&Method::GET, "/settings") => tokio::task::spawn_blocking(move || {
            reply(
                StatusCode::OK,
                s.settings.response(
                    Native.folders(&s.settings.value.folders),
                    Native.terminals(),
                ),
            )
        }),
        _ => return reply(StatusCode::NOT_FOUND, error("unknown endpoint")),
    };
    match job.await {
        Ok(response) => response,
        Err(_) => reply(StatusCode::INTERNAL_SERVER_ERROR, error("internal error")),
    }
}
async fn stop() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
    tokio::select! {_=term.recv()=>{},_=tokio::signal::ctrl_c()=>{}}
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
#[tokio::main]
pub async fn run() -> Result<()> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port()?)).await?;
    let port = listener.local_addr()?.port();
    let mut runtime = crate::runtime::Published::open(platform::runtime_root())?;
    let config = platform::config_root().join(Path::new("happy-bot/config.json"));
    let session = Session {
        settings: Settings::load(&config, &platform::home()),
        state: SessionState {
            schema: SCHEMA.into(),
            status: "idle".into(),
            user: platform::username(),
            uid: platform::uid(),
            pid: std::process::id(),
            base_url: format!("http://127.0.0.1:{port}"),
            last_error: String::new(),
            last_context_kind: String::new(),
            last_activity_at: String::new(),
            root_broker: platform::broker(),
        },
        token: make_token()?,
        hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
    };
    runtime.write("token", session.token.as_bytes())?;
    runtime.write("daemon.json", &serde_json::to_vec_pretty(&session.state)?)?;
    let session = Arc::new(session);
    let router = Router::new()
        .fallback(dispatch)
        .layer(middleware::from_fn_with_state(session.clone(), authorize))
        .with_state(session);
    axum::serve(listener, router)
        .with_graceful_shutdown(stop())
        .await?;
    Ok(())
}
