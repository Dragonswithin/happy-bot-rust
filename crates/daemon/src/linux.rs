//! Linux session server for the two Stage 1 desktop reads.
//!
//! The foreground entry point binds IPv4 loopback, obtains the runtime directory lock,
//! loads one settings snapshot and publishes its token and state through the runtime module.
//! Every route rejects OPTIONS, unlisted Host values and browser Origins before checking
//! the trimmed bearer in constant time. JSON replies have an explicit byte length and
//! no-store caching. Axum serves independent connections while blocking discovery runs on
//! Tokio's blocking pool. Startup errors propagate to main. On SIGTERM or Ctrl-C the server
//! drains requests, then drops the runtime guard to remove matching files owned by this run.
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
    settings: std::result::Result<Settings, String>,
    state: SessionState,
    token: String,
    hosts: [String; 2],
}
fn reply(status: StatusCode, payload: impl Serialize) -> Response<Body> {
    // The original JSON bridge emitted sorted object keys at every nesting level.
    let wire = serde_json::to_value(payload).expect("response has a JSON representation");
    let bytes = serde_json::to_vec(&wire).expect("JSON response serializes");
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
    let health = req.method() == Method::GET && req.uri().path() == "/health";
    if let Err(reason) = &s.settings {
        if health {
            let mut body = serde_json::to_value(&s.state).expect("state serializes");
            body["status"] = "recovery".into();
            body["settings_error"] = reason.as_str().into();
            body["settings_source"] = "invalid".into();
            body["recovery"] = "Correct config.json and restart the session daemon.".into();
            return reply(StatusCode::OK, body);
        }
        return reply(
            StatusCode::SERVICE_UNAVAILABLE,
            serde_json::json!({
                "ok":false, "code":"invalid_settings", "error":reason
            }),
        );
    }
    if !health && (req.method() != Method::GET || req.uri().path() != "/settings") {
        return reply(StatusCode::NOT_FOUND, error("unknown endpoint"));
    }
    let job = tokio::task::spawn_blocking(move || {
        let settings = s.settings.as_ref().expect("validated snapshot");
        if health {
            let mut state = s.state.clone();
            state.root_broker = platform::broker();
            reply(
                StatusCode::OK,
                settings.health(state, &platform::monthly_costs()),
            )
        } else {
            reply(
                StatusCode::OK,
                settings.response(Native.folders(&settings.value.folders), Native.terminals()),
            )
        }
    });
    match job.await {
        Ok(response) => response,
        Err(_) => reply(StatusCode::INTERNAL_SERVER_ERROR, error("internal error")),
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
#[tokio::main]
pub async fn run() -> Result<()> {
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port()?)).await?;
    let port = listener.local_addr()?.port();
    // Install signal handlers before token/state become visible to clients.
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut runtime = crate::runtime::Published::open(platform::runtime_root())?;
    let config = platform::config_root().join(Path::new("happy-bot/config.json"));
    let settings = Settings::load(&config, &platform::home());
    let status = if settings.is_ok() { "idle" } else { "recovery" };
    let session = Session {
        settings,
        state: SessionState {
            schema: SCHEMA.into(),
            status: status.into(),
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
    let router = application(Router::new(), Arc::new(session));
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            tokio::select! {_=term.recv()=>{},_=interrupt.recv()=>{}}
        })
        .await?;
    Ok(())
}

fn application(routes: Router<Arc<Session>>, session: Arc<Session>) -> Router {
    routes
        .fallback(dispatch)
        .layer(middleware::from_fn_with_state(session.clone(), authorize))
        .with_state(session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::{get, post};
    use futures_util::{StreamExt, stream};
    use std::{convert::Infallible, io::Read, time::Duration};
    use tokio::sync::Notify;

    #[tokio::test]
    async fn control_request_completes_while_first_response_is_streaming() {
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let gate = Arc::new(Notify::new());
        let signal = Arc::clone(&gate);
        let routes = Router::new()
            .route(
                "/stream",
                get(move || async move {
                    let first = stream::iter([Ok::<_, Infallible>("a")]);
                    let last = stream::once(async move {
                        gate.notified().await;
                        Ok("b")
                    });
                    Response::builder()
                        .header(header::CONTENT_LENGTH, 2)
                        .header(header::CACHE_CONTROL, "no-store")
                        .body(Body::from_stream(first.chain(last)))
                        .unwrap()
                }),
            )
            .route(
                "/control",
                post(move || async move {
                    signal.notify_one();
                    reply(StatusCode::OK, serde_json::json!({"ok":true}))
                }),
            );
        let home = tempfile::tempdir().unwrap();
        let session = Session {
            settings: Settings::load(&home.path().join("config.json"), home.path()),
            hosts: [addr.to_string(), format!("localhost:{}", addr.port())],
            token: "test".into(),
            state: SessionState {
                schema: SCHEMA.into(),
                status: "idle".into(),
                user: "test".into(),
                uid: 1000,
                pid: std::process::id(),
                base_url: format!("http://{addr}"),
                last_error: String::new(),
                last_context_kind: String::new(),
                last_activity_at: String::new(),
                root_broker: happy_bot_core::Broker {
                    available: false,
                    path: String::new(),
                    group: String::new(),
                    admin_group: false,
                },
            },
        };
        let app = application(routes, Arc::new(session));
        let service = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        tokio::task::spawn_blocking(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .proxy(None)
                .timeout_global(Some(Duration::from_secs(4)))
                .build()
                .into();
            let mut reply = agent
                .get(format!("http://{addr}/stream"))
                .header("Authorization", "Bearer test")
                .call()
                .unwrap();
            assert_eq!(reply.headers()["content-length"], "2");
            assert!(!reply.headers().contains_key("transfer-encoding"));
            let mut body = reply.body_mut().as_reader();
            let mut frame = [0];
            body.read_exact(&mut frame).unwrap();
            assert_eq!(&frame, b"a");
            let control = agent
                .post(format!("http://{addr}/control"))
                .header("Authorization", "Bearer test")
                .send_empty()
                .unwrap();
            assert_eq!(control.status().as_u16(), 200);
            body.read_exact(&mut frame).unwrap();
            assert_eq!(&frame, b"b");
        })
        .await
        .unwrap();
        service.abort();
    }
}
