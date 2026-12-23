//! Session server for status, settings, instant search and conversations.
//!
//! Modules that need Linux desktop services are left out on Windows, where `absent`
//! answers for the ones shared code calls.
//!
//! The foreground entry point binds IPv4 loopback, obtains the runtime directory lock,
//! loads one settings snapshot and publishes its token and state through the runtime module.
//! Every route rejects OPTIONS, unlisted Host values and browser Origins before checking
//! the trimmed bearer in constant time. JSON replies have an explicit byte length and
//! no-store caching. Axum serves independent connections while blocking discovery runs on
//! Tokio's blocking pool. Startup errors propagate to main. When `stop` reports a request to end, the server
//! drains requests, stops reading aloud, listening and the wake word listener (`speech::close`),
//! then drops the runtime guard to remove matching files owned by this run.
//!
//! `--always-on` (Linux) runs the same session on a computer without a desktop: `always_on`
//! says what that changes, and `serve` then starts nothing that watches or serves a desktop.
#[cfg(windows)]
mod absent;
mod accounting;
mod actions;
mod always_on;
mod answers;
mod api;
#[cfg(target_os = "linux")]
mod app_actions;
mod app_facts;
#[cfg(target_os = "linux")]
mod app_servers;
mod assistant;
mod attachments;
#[cfg(target_os = "linux")]
mod browsers;
mod characters;
mod clocks;
mod context;
mod controls;
mod desktop;
mod doctor;
mod documents;
mod downloads;
mod history;
mod home;
mod icon;
mod jobs;
mod meaning;
mod models;
mod network;
mod notify;
mod office;
mod permissions;
mod pim;
mod png;
mod preferences;
mod process;
mod provider;
mod redaction;
mod reminders;
mod rewrite;
mod routines;
mod search;
mod sounds;
mod stop;
mod storage;
mod store;
mod tasks;
mod tools;
mod turns;
mod undo;
mod unread;
mod web;
// These need Linux desktop services. `absent` stands in for the ones that
// shared code calls.
#[cfg(target_os = "linux")]
mod app_bus;
#[cfg(target_os = "linux")]
mod atspi;
#[cfg(target_os = "linux")]
mod bus;
#[cfg(target_os = "linux")]
mod desktop_context;
#[cfg(target_os = "linux")]
mod engine;
#[cfg(target_os = "linux")]
mod kwin;
#[cfg(target_os = "linux")]
mod library;
#[cfg(target_os = "linux")]
mod managed;
#[cfg(target_os = "linux")]
mod notices;
#[cfg(target_os = "linux")]
mod packages;
#[cfg(target_os = "linux")]
mod phone;
#[cfg(target_os = "linux")]
mod photos;
#[cfg(target_os = "linux")]
mod pictures;
#[cfg(target_os = "linux")]
mod runner;
#[cfg(target_os = "linux")]
mod screenshots;
#[cfg(target_os = "linux")]
mod selection;
#[cfg(target_os = "linux")]
mod speech;
#[cfg(target_os = "linux")]
mod system;
#[cfg(target_os = "linux")]
mod system_tools;
#[cfg(windows)]
#[path = "session/system_tools/windows.rs"]
mod system_tools;
#[cfg(target_os = "linux")]
mod terminal;
#[cfg(target_os = "linux")]
mod typing;
#[cfg(target_os = "linux")]
mod units;
#[cfg(target_os = "linux")]
mod wallpapers;
#[cfg(windows)]
use absent::*;
use axum::{
    Router,
    body::Body,
    extract::State,
    http::{Method, Request, Response, StatusCode, header},
    middleware::{self, Next},
    response::IntoResponse,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use happy_bot_core::{SCHEMA, SessionState, error};
use happy_bot_platform::{self as platform, DesktopPlatform, Native};
use serde::Serialize;
use std::{env, future::IntoFuture, net::Ipv4Addr, sync::Arc, time::Duration};
use subtle::ConstantTimeEq;
use tokio::{sync::Semaphore, time::timeout};

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

struct Session {
    // One receiver for each accepted turn, including background and preflight work.
    stopping: tokio::sync::watch::Sender<bool>,
    jobs: jobs::Jobs,
    meaning: meaning::Index,
    windows: desktop::Windows,
    monitor: system::Monitor,
    phones: Arc<phone::Hub>,
    archive: history::Archive,
    gate: Arc<permissions::Gate>,
    turns: turns::Registry,
    settings: std::result::Result<preferences::Profile, String>,
    state: SessionState,
    token: String,
    hosts: [String; 2],
    recent: std::sync::Mutex<Vec<happy_bot_core::search::Hit>>,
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
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert("x-happy-bot-pid", s.state.pid.into());
    response
}

// A timed-out filesystem call may still be running. Keep its slot until the
// worker actually exits, and reserve independent capacity for interactive requests.
static HEALTH_READS: Semaphore = Semaphore::const_new(3);
static SETTINGS_READS: Semaphore = Semaphore::const_new(3);
async fn bounded<T: Send + 'static>(
    slots: &'static Semaphore,
    limit: Duration,
    read: impl FnOnce() -> T + Send + 'static,
) -> std::result::Result<T, &'static str> {
    let permit = slots.try_acquire().map_err(|_| "service busy")?;
    let job = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        read()
    });
    timeout(limit, job)
        .await
        .map_err(|_| "read timed out")?
        .map_err(|_| "read failed")
}

fn problem(issue: api::Fault) -> Response<Body> {
    let status = match issue.code {
        "unknown" => return reply(StatusCode::NOT_FOUND, error("unknown endpoint")),
        "invalid" => StatusCode::BAD_REQUEST,
        "disabled" | "not_configured" | "no_desktop" => StatusCode::CONFLICT,
        "not_allowed" | "denied" | "local_only" | "private" => StatusCode::FORBIDDEN,
        "timeout" => StatusCode::GATEWAY_TIMEOUT,
        "busy" | "unavailable" => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::BAD_GATEWAY,
    };
    reply(
        status,
        serde_json::json!({"ok":false,"code":issue.code,"error":issue.message}),
    )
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
    if let Some(no_desktop) = always_on::refuses(req.uri().path()) {
        return no_desktop.response();
    }
    // An update holds the exclusive lock through restart. In-flight changes
    // must finish first. Streaming turns acquire their own longer-lived lock.
    // On Windows the holder itself asks the daemon to end.
    let _change = if matches!(req.method().as_str(), "POST" | "PUT")
        && !matches!(
            req.uri().path(),
            "/ask" | "/chat/viewing" | "/cancel" | "/approve" | "/session/stop"
        ) {
        match crate::runtime::hold_update() {
            Ok(guard) => guard,
            Err(_) => return problem(updating()),
        }
    } else {
        None
    };
    if !health && (req.method() != Method::GET || req.uri().path() != "/settings") {
        if !matches!(
            (req.method().as_str(), req.uri().path()),
            ("GET", "/search" | "/quick" | "/quick/recent") | ("POST", "/open" | "/quick/activate")
        ) {
            return api::route(s, req).await;
        }
        return match actions::route(s, req).await {
            Ok(value) => reply(StatusCode::OK, value),
            Err(issue) => problem(issue),
        };
    }
    let pool = if health {
        &HEALTH_READS
    } else {
        &SETTINGS_READS
    };
    let result = bounded(pool, Duration::from_secs(2), move || {
        let settings = s.settings();
        if health {
            let mut state = s.state.clone();
            s.runtime_status(&mut state);
            state.root_broker = platform::broker();
            let costs = if settings.needs_accounting() {
                platform::monthly_costs()
            } else {
                happy_bot_core::MonthlyCosts::empty()
            };
            let active = s.stopping.receiver_count();
            if active > 0 {
                state.status = "busy".into();
            }
            let mut body = serde_json::json!(settings.health(state, &costs));
            #[cfg(windows)]
            {
                body["missing"] = absent::missing().into();
            }
            #[cfg(target_os = "linux")]
            {
                body["phones"] = s.phones.paired().into();
            }
            body["active_turns"] = active.into();
            body["pending_work"] =
                (s.jobs.any_working() || s.applying_settings() || pictures::working()).into();
            reply(StatusCode::OK, body)
        } else {
            reply(
                StatusCode::OK,
                preferences::versioned(serde_json::json!(
                    settings.response(Native.folders(&settings.value.folders), Native.terminals(),)
                )),
            )
        }
    })
    .await;
    result.unwrap_or_else(|msg| reply(StatusCode::SERVICE_UNAVAILABLE, error(msg)))
}
fn updating() -> api::Fault {
    api::Fault::new(
        "busy",
        "Happy Bot is updating. Try again when it has restarted.",
    )
}
fn make_token() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
/// The port that was asked for, and whether this is the always-on mode.
fn options() -> Result<(Option<u16>, bool)> {
    let mut host = env::var("HAPPY_BOT_DAEMON_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let mut value = env::var("HAPPY_BOT_DAEMON_PORT").ok();
    let mut foreground = false;
    let mut always_on = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--foreground" => foreground = true,
            // A computer without a desktop. Windows always has one.
            "--always-on" if cfg!(target_os = "linux") => always_on = true,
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
        Some(s) => Ok((Some(s.parse()?), always_on)),
        None => Ok((None, always_on)),
    }
}
pub fn run() -> Result<()> {
    #[cfg(target_os = "linux")]
    if env::args().nth(1).as_deref() == Some("library-update") {
        return library::scheduled_main();
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(20)
        .enable_all()
        .build()?;
    let result = rt.block_on(serve());
    rt.shutdown_timeout(Duration::from_millis(250));
    result
}
async fn serve() -> Result<()> {
    let (requested, without_desktop) = options()?;
    always_on::choose(without_desktop);
    let preferred = requested.unwrap_or_else(platform::default_port);
    let listener = match tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, preferred)).await {
        Err(e) if requested.is_none() && e.kind() == std::io::ErrorKind::AddrInUse => {
            tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?
        }
        result => result?,
    };
    let port = listener.local_addr()?.port();
    let mut stop_request = stop::Stop::listen()?;
    let mut runtime = crate::runtime::Published::open(platform::runtime_root())?;
    #[cfg(target_os = "linux")]
    let _previews = pictures::sessions::PreviewCleanup::start();
    let config = platform::settings_dir().join("config.json");
    // Scheduled feature-store moves run before any store opens. A copy can take
    // as long as the data needs, so this read has no time limit.
    let pending = config.clone();
    tokio::task::spawn_blocking(move || {
        if undo::recover().is_err() {
            eprintln!("Some undo snapshots could not be checked.");
        }
        if let Ok(profile) = preferences::Profile::load(&pending, &platform::home()) {
            storage::before_start(&profile.read().value)
        }
    })
    .await?;
    let settings = bounded(&SETTINGS_READS, Duration::from_secs(3), move || {
        preferences::Profile::load(&config, &platform::home())
    })
    .await
    .unwrap_or_else(|err| Err(format!("could not read config.json: {err}")));
    let status = if settings.is_ok() { "idle" } else { "recovery" };
    let session = Session {
        stopping: Default::default(),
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
        jobs: Default::default(),
        meaning: Default::default(),
        windows: Default::default(),
        monitor: Default::default(),
        phones: Default::default(),
        archive: Default::default(),
        gate: Default::default(),
        turns: Default::default(),
        recent: Default::default(),
        hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
    };
    if let Ok(profile) = &session.settings
        && session
            .archive
            .retention(profile.read().value.history_days)
            .is_err()
    {
        eprintln!("Some conversations could not be checked for retention.");
    }
    if !always_on::on() {
        desktop::repair_login();
    }
    runtime.write("token", session.token.as_bytes())?;
    runtime.write("daemon.json", &serde_json::to_vec_pretty(&session.state)?)?;
    let session = Arc::new(session);
    if session.settings.is_ok() {
        session.monitor.icon.start();
        tokio::spawn(reminders::watch(session.clone()));
        tokio::spawn(meaning::refresh(session.clone()));
        #[cfg(windows)]
        tokio::spawn(routines::keeper::watch(session.clone()));
        #[cfg(all(windows, feature = "commands"))]
        tokio::spawn(tools::sandbox::keep_index());
        #[cfg(target_os = "linux")]
        {
            tokio::spawn(routines::events::watch(session.clone()));
            tokio::spawn(search::searxng::update_loop(session.clone()));
            tokio::spawn(pictures::update_loop(session.clone()));
            tokio::spawn(library::start(session.clone()));
            tokio::spawn(phone::run(session.clone()));
            // Listening for the wake word and reading the desktop's notifications
            // belong to a desktop.
            if !always_on::on() {
                tokio::spawn(speech::start(session.clone()));
                tokio::spawn(notices::start());
            }
        }
        let routine_session = session.clone();
        tokio::task::spawn_blocking(move || routine_session.reconcile());
    }
    // The readings are for the System page and for alerts. Without a desktop the page
    // and the alerts are a phone's.
    #[cfg(target_os = "linux")]
    if session.settings.is_ok() && (always_on::on() || env::var_os("WAYLAND_DISPLAY").is_some()) {
        tokio::spawn(system::sample(session.clone()));
        if !always_on::on() && bus::desktop("KDE") {
            tokio::spawn(runner::start(session.clone()));
        }
    }
    let stopping = session.stopping.clone();
    let router = application(Router::new(), session);
    let (stop, wait) = tokio::sync::oneshot::channel();
    let server = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = wait.await;
        })
        .into_future();
    tokio::pin!(server);
    tokio::select! {
        result=&mut server => return Ok(result?),
        _=stop_request.asked()=>{}
    }
    let _ = stop.send(());
    stopping.send_replace(true);
    tokio::task::spawn_blocking(speech::close).await?;
    // Let cancellation close tool calls, save history and send the terminal
    // event before waiting briefly for unrelated HTTP long polls to end.
    let drain = async {
        if timeout(Duration::from_secs(30), stopping.closed())
            .await
            .is_err()
        {
            eprintln!("Still waiting for an assistant turn at shutdown.");
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    tokio::select! {
        result = &mut server => {
            result?;
            let _ = timeout(Duration::from_secs(30), stopping.closed()).await;
        }
        _ = drain => {}
    }
    Ok(())
}

fn application(routes: Router<Arc<Session>>, session: Arc<Session>) -> Router {
    routes
        .fallback(dispatch)
        .layer(middleware::from_fn_with_state(session.clone(), authorize))
        .layer(middleware::from_fn(unread::finish))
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
            stopping: Default::default(),
            settings: preferences::Profile::load(&home.path().join("config.json"), home.path()),
            jobs: Default::default(),
            meaning: Default::default(),
            windows: Default::default(),
            monitor: Default::default(),
            phones: Default::default(),
            archive: Default::default(),
            gate: Default::default(),
            turns: Default::default(),
            recent: Default::default(),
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
