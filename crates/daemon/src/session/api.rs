//! Common HTTP boundary for additional authenticated assistant services.
use super::{Session, preferences::Update, reply};
use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, Response, StatusCode},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

pub(super) struct Input {
    pub method: Method,
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub body: Value,
}
impl Input {
    pub fn arg(&self, key: &str) -> &str {
        self.body[key]
            .as_str()
            .or_else(|| self.query.get(key).map(String::as_str))
            .unwrap_or_default()
    }
    pub fn flag(&self, key: &str) -> bool {
        self.body[key] == true
            || self
                .query
                .get(key)
                .is_some_and(|s| matches!(s.as_str(), "true" | "1" | "yes"))
    }
    async fn read(req: Request<Body>) -> Result<Self> {
        let (parts, body) = req.into_parts();
        let mut query = BTreeMap::new();
        for (key, value) in url::form_urlencoded::parse(parts.uri.query().unwrap_or("").as_bytes())
        {
            query.entry(key.into_owned()).or_insert(value.into_owned());
        }
        let payload = if parts.method == Method::GET {
            json!({})
        } else {
            let limit = if parts.uri.path() == "/import" {
                128 * 1024 * 1024
            } else {
                8 * 1024 * 1024
            };
            let bytes = tokio::time::timeout(Duration::from_secs(8), to_bytes(body, limit))
                .await
                .map_err(|_| Fault::invalid("Request body timed out."))?
                .map_err(|_| Fault::invalid("Cannot read the request or it is too large."))?;
            serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| Fault::invalid("A JSON object is required."))?
        };
        Ok(Self {
            method: parts.method,
            path: parts.uri.path().into(),
            query,
            body: payload,
        })
    }
}

#[derive(Debug, Clone)]
pub(super) struct Fault {
    pub code: &'static str,
    pub message: String,
}
pub(super) type Result<T = Value> = std::result::Result<T, Fault>;
impl Fault {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self::new("invalid", msg)
    }
    pub fn denied(msg: impl Into<String>) -> Self {
        Self::new("denied", msg)
    }
    pub fn failed(msg: impl Into<String>) -> Self {
        Self::new("failed", msg)
    }
    pub fn missing(msg: impl Into<String>) -> Self {
        Self::new("not_found", msg)
    }
    pub fn response(self) -> Response<Body> {
        let status = match self.code {
            "unknown" => {
                return reply(
                    StatusCode::NOT_FOUND,
                    happy_bot_core::error("unknown endpoint"),
                );
            }
            "missing" | "not_found" => StatusCode::NOT_FOUND,
            "denied" | "local_only" | "private" | "disabled" => StatusCode::FORBIDDEN,
            "conflict" | "stale" | "busy" | "budget" | "not_configured" | "declined" => {
                StatusCode::CONFLICT
            }
            // The reference sends `tool_failed` with 422 for a screenshot edit
            // and with 502 for a search tool or the library reader.
            "failed" | "storage" | "edit_failed" => StatusCode::UNPROCESSABLE_ENTITY,
            "unavailable" | "audio_unavailable" => StatusCode::SERVICE_UNAVAILABLE,
            "unreachable" | "tool_failed" => StatusCode::BAD_GATEWAY,
            "timeout" => StatusCode::GATEWAY_TIMEOUT,
            _ => StatusCode::BAD_REQUEST,
        };
        let code = if self.code == "edit_failed" {
            "tool_failed"
        } else {
            self.code
        };
        reply(status, json!({"ok":false,"code":code,"error":self.message}))
    }
}
impl From<happy_bot_core::search::Problem> for Fault {
    fn from(e: happy_bot_core::search::Problem) -> Self {
        Self::new(e.code, e.error)
    }
}
pub(super) fn ok() -> Value {
    json!({"ok":true})
}
pub(super) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    static POOL: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(12);
    super::bounded(&POOL, Duration::from_secs(30), f)
        .await
        .map_err(|e| Fault::new("unavailable", e))?
}
pub(super) async fn route(s: Arc<Session>, req: Request<Body>) -> Response<Body> {
    let r = match Input::read(req).await {
        Ok(input) => input,
        Err(e) => return e.response(),
    };
    let result = match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/check") => super::doctor::run(&s).await,
        ("GET", "/export") => blocking(move || super::history::export(&s)).await,
        ("POST", "/import") => s.save_and_apply(Update::Import(r.body)).await,
        ("GET", "/conversations/search") => {
            blocking(move || super::history::said(&s, r.arg("q"), 24)).await
        }
        ("GET", "/conversations" | "/conversation")
        | (
            "POST",
            "/cancel"
            | "/conversations/pin"
            | "/conversations/delete"
            | "/conversations/export"
            | "/history/clear"
            | "/chat/viewing",
        ) => blocking(move || super::history::route(&s, &r)).await,
        ("GET", "/quick-settings") | ("POST", "/quick-settings" | "/quick-settings/session") => {
            super::controls::route(&s, &r).await
        }
        ("GET", "/calendar/events" | "/pim")
        | ("POST", "/pim/dav" | "/pim/dav/discover" | "/pim/dav/remove" | "/pim/mail/remove") => {
            super::pim::route(s, &r).await
        }
        ("GET" | "POST", "/calendar/clocks") => {
            blocking(move || super::clocks::route(&s, &r)).await
        }
        ("GET" | "POST", "/tasks") => blocking(move || super::tasks::route(&s, &r)).await,
        ("GET", "/reminders") | ("POST", "/reminders/cancel") => {
            blocking(move || super::reminders::route(&r)).await
        }
        ("POST", "/sound/preview" | "/sound/play") => super::sounds::route(&s, &r).await,
        ("POST", "/ask") => return super::assistant::ask(s, r),
        ("GET", "/speech/catalog" | "/speech/status" | "/speech/voices" | "/voice/hands-free")
        | (
            "POST",
            "/speech/piper-voices"
            | "/speech/read"
            | "/speech/sample"
            | "/speech/setup"
            | "/speech/stop"
            | "/voice/check"
            | "/voice/find"
            | "/voice/listen"
            | "/voice/prepare"
            | "/voice/stop"
            | "/voice/hands-free"
            | "/voice/hands-free/stop",
        ) => return super::speech::route(s, r).await,
        ("POST", "/approve") => s.gate.resolve(&r),
        ("POST", "/attachments/preview") => super::attachments::load(&s, &r.body["paths"])
            .await
            .map(|files| json!({"ok":true,"items":files.previews})),
        ("GET", "/context/usage") => super::context::preview(&s, &r).await,
        ("GET" | "POST", "/models/local-engine/tune") => super::engine::tuning::route(s, &r),
        ("GET", "/models/local-engine")
        | ("POST", "/models/local-engine" | "/models/local-engine/restart") => {
            super::engine::route(&s, &r).await
        }
        (
            "GET",
            "/models/presets" | "/models/thinking" | "/setup/options" | "/models/installed"
            | "/models/starter",
        )
        | (
            "POST",
            "/setup/options/refresh"
            | "/models/installed/delete"
            | "/models/starter"
            | "/models/starter/stop",
        )
        | (
            "POST",
            "/models/probe" | "/models/discover" | "/models/own-server" | "/models/use"
            | "/models/test" | "/models/check",
        ) => super::models::route(&s, &r).await,
        ("POST", "/open/web") => match super::platform::files::web_opener(r.arg("location")) {
            Ok(cmd) => super::actions::launch(cmd)
                .await
                .map(|()| ok())
                .map_err(Into::into),
            Err(e) => Err(e.into()),
        },
        ("GET", "/web/start")
        | ("POST", "/web/site" | "/web/search/remember" | "/quick/recent/remove") => {
            blocking(move || super::web::route(&s, &r)).await
        }
        ("POST", "/search/choices" | "/search/use") => super::search::setup::route(s, &r).await,
        ("GET", "/tools/catalog") | ("POST", "/tools/run") => super::tools::serve(s, &r).await,
        ("GET", "/tools/servers") => super::search::mcp::servers(&s, r.arg("name")).await,
        ("GET", "/tools/discover") | ("POST", "/tools/scan" | "/tools/import") => {
            let apps = super::app_servers::find().await;
            blocking(move || super::search::discovery::route(&s, &r, &apps)).await
        }
        ("GET", "/search/documents" | "/search/meaning/setup")
        | ("POST", "/search/meaning" | "/search/meaning/setup") => {
            super::meaning::route(s, &r).await
        }
        ("GET", "/search/web") => {
            super::search::web(&s, r.arg("q"), r.arg("limit").parse().unwrap_or(8))
                .await
                .map(|mut hits| {
                    for hit in &mut hits {
                        hit["location"] = hit["url"].clone();
                        hit["source"] = "web".into();
                        if let Some((key, _)) =
                            hit["url"].as_str().and_then(happy_bot_core::site_identity)
                        {
                            hit["site_host"] = key.into();
                        }
                    }
                    json!({"ok":true,"hits":hits,"query":r.arg("q")})
                })
        }
        ("GET", "/system/overview" | "/system/programs")
        | ("POST", "/system/stop" | "/system/smart-access") => super::system::route(s, r).await,
        #[cfg(windows)]
        ("POST", "/session/stop") => {
            super::stop::request();
            Ok(ok())
        }
        ("GET", "/icon/activity") | ("POST", "/icon/nudge/dismiss") => {
            super::icon::route(&s, &r).await
        }
        ("GET", "/app" | "/app/wait" | "/panel" | "/shortcuts")
        | ("POST", "/app" | "/app/show" | "/app/panel-press" | "/panel" | "/shortcuts") => {
            super::desktop::route(&s, &r).await
        }
        ("GET", "/library" | "/library/search" | "/library/page" | "/library/article")
        | (
            "POST",
            "/library/choices"
            | "/library/use"
            | "/library/remove"
            | "/library/off"
            | "/library/auto-update"
            | "/library/update-now"
            | "/library/cancel"
            | "/library/reload",
        ) => super::library::route(s, &r).await,
        ("GET", "/storage")
        | ("POST", "/storage" | "/storage/check" | "/storage/cancel" | "/storage/ssds") => {
            super::storage::route(s, &r).await
        }
        ("POST", "/searxng") => super::search::searxng::route(&s, r.arg("action")).await,
        ("GET", "/pictures" | "/pictures/local" | "/pictures/make" | "/pictures/session")
        | (
            "POST",
            "/pictures"
            | "/pictures/check"
            | "/pictures/copy"
            | "/pictures/delete"
            | "/pictures/local"
            | "/pictures/local/remove"
            | "/pictures/make"
            | "/pictures/save"
            | "/pictures/test"
            | "/pictures/wallpaper",
        ) => super::pictures::route(s, &r).await,
        ("POST", "/wallpapers/set") => super::wallpapers::route(&s, &r).await,
        ("GET", "/home")
        | ("POST", "/home" | "/home/remove" | "/home/setup" | "/home/own/remove") => {
            super::home::route(s, &r).await
        }
        ("POST", "/services/homeassistant") => super::home::command(&r).await,
        ("GET", "/photos" | "/photos/immich" | "/photos/search")
        | ("POST", "/photos" | "/photos/check" | "/photos/immich" | "/photos/immich/remove") => {
            super::photos::route(s, &r).await
        }
        ("POST", "/services/immich") => super::photos::command(&r).await,
        ("GET", "/phones" | "/phones/wait" | "/phones/chat")
        | (
            "POST",
            "/phones"
            | "/phones/pair"
            | "/phones/pair/answer"
            | "/phones/pair/cancel"
            | "/phones/relay"
            | "/phones/relay/remove"
            | "/phones/address"
            | "/phones/remove"
            | "/phones/update",
        ) => super::phone::desk::route(&s, &r).await,
        ("GET" | "POST", "/office" | "/office/install") => super::office::route(s, &r).await,
        ("POST", "/pim/mail" | "/pim/mail/check" | "/pim/mail/guess")
        | ("POST", "/pim/radicale/setup" | "/pim/radicale/share" | "/pim/radicale/remove") => {
            super::pim::route(s, &r).await
        }
        ("POST", "/services/radicale") => super::pim::command(&r).await,
        ("GET", "/routines/briefing") => super::routines::route(&s, &r),
        ("GET", "/context" | "/context/app") => super::desktop_context::route(&s, &r).await,
        ("POST", "/context/screenshot" | "/context/screenshot/edit" | "/screenshot") => {
            super::screenshots::route(&s, &r).await
        }
        ("GET", "/selection") | ("POST", "/selection/rewrite" | "/selection/replace") => {
            super::selection::route(&s, &r).await
        }
        ("GET", "/typing") | ("POST", "/typing/allow") => super::typing::route(&r).await,
        ("GET" | "POST", "/quick/app") | ("POST", "/project/open" | "/open/browser-focus") => {
            super::app_actions::route(&s, &r).await
        }
        ("GET", "/spend") => blocking(super::accounting::summary).await,
        ("GET", "/memory") => blocking(move || super::preferences::route(&s, &r)).await,
        ("PUT", "/settings") | ("POST", "/ui" | "/memory") => {
            s.save_and_apply(Update::Settings(r)).await
        }
        _ => Err(Fault::new("unknown", "unknown endpoint")),
    };
    match result {
        Ok(body) => reply(StatusCode::OK, body),
        Err(e) => e.response(),
    }
}
