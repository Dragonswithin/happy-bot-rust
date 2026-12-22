//! Shared configuration and desktop response types. The daemon combines a validated settings
//! snapshot with session discovery and accounting. Health and settings are projections of the
//! same snapshot. Serialization redacts credential values and performs no desktop I/O.
mod accounting;
pub use accounting::MonthlyCosts;
mod models;
pub use models::{Need, loopback};
pub mod paths;
pub mod schema;
pub mod search;
mod settings;
use schema::{Config, InputEngine, Ui};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
pub use settings::{Settings, site_identity};
use std::collections::BTreeMap;
pub const SCHEMA: &str = "happy_bot_daemon.v1";
pub fn defaults() -> Value {
    serde_json::to_value(settings::default_config()).expect("default settings serialize")
}
pub fn error(message: &str) -> Value {
    json!({"ok":false,"error":message})
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Broker {
    pub available: bool,
    pub path: String,
    pub group: String,
    pub admin_group: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct SessionState {
    pub schema: String,
    pub status: String,
    pub user: String,
    pub uid: u32,
    pub pid: u32,
    pub base_url: String,
    pub last_error: String,
    pub last_context_kind: String,
    pub last_activity_at: String,
    pub root_broker: Broker,
}
#[derive(Serialize)]
pub struct SettingsReply<'a> {
    ok: bool,
    settings: &'a Config,
    ranked_models: Vec<&'a str>,
    effective_folders: BTreeMap<String, String>,
    terminals: Vec<&'static str>,
    suggested_instructions: String,
}
#[derive(Serialize)]
struct PickerModel<'a> {
    name: &'a str,
    online: bool,
    own_server: bool,
    vision: bool,
    context_window: i64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unavailable: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    accounting_unknown: bool,
}
#[derive(Serialize)]
struct Setup {
    file_search: bool,
    web_search: bool,
    model: bool,
}
#[derive(Serialize)]
struct VoiceStatus {
    enabled: bool,
    listening: bool,
}
#[derive(Serialize)]
pub struct Health<'a> {
    #[serde(flatten)]
    state: SessionState,
    setup: Setup,
    services: search::Services,
    models: Vec<PickerModel<'a>>,
    ui: &'a Ui,
    voice: VoiceStatus,
    library: bool,
    skynet: bool,
    photos: bool,
    settings_error: &'a str,
    settings_source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    accounting_error: Option<&'static str>,
}
impl Settings {
    pub fn response(
        &self,
        folders: BTreeMap<String, String>,
        terminals: Vec<&'static str>,
    ) -> SettingsReply<'_> {
        SettingsReply {
            ok: true,
            settings: &self.value,
            ranked_models: self.value.ranked(),
            effective_folders: folders,
            terminals,
            suggested_instructions: schema::Agent::default().instructions,
        }
    }
    pub fn needs_accounting(&self) -> bool {
        self.value.models.values().any(schema::Model::capped)
    }
    pub fn health(&self, state: SessionState, costs: &MonthlyCosts) -> Health<'_> {
        let s = &self.value;
        let mut accounting_error = None;
        let models = s
            .ranked()
            .into_iter()
            .map(|name| {
                let m = &s.models[name];
                let online = !m.private();
                let cap = m.monthly_cap.as_f64().unwrap_or_default();
                let cost = costs.cost(name);
                let accounting_unknown = m.capped() && cost.is_none();
                if accounting_unknown {
                    accounting_error =
                        Some("Monthly spending is unavailable for one or more capped models.");
                }
                let over_cap = m.capped() && cost.is_none_or(|v| v >= cap);
                PickerModel {
                    name,
                    online,
                    own_server: m.own_server,
                    vision: m.vision,
                    context_window: m.context_window,
                    accounting_unknown,
                    unavailable: over_cap || (online && s.agent.local_only),
                }
            })
            .collect();
        Health {
            accounting_error,
            state,
            models,
            services: search::Services::inspect(s),
            setup: Setup {
                file_search: s.roles.contains_key("file_search"),
                web_search: s.roles.contains_key("web_search"),
                model: !s.models.is_empty(),
            },
            ui: &s.ui,
            voice: VoiceStatus {
                enabled: s.voice.enabled
                    && (s.voice.input_engine != InputEngine::Service
                        || !s.voice.base_url.is_empty()),
                listening: false,
            },
            library: s.library.as_ref().is_some_and(|l| {
                !l.books.is_empty() && s.tool_servers.get(&l.server).is_some_and(|t| t.enabled)
            }),
            skynet: s.skynet_mode,
            photos: s.photos.enabled,
            settings_error: "",
            settings_source: if self.from_file { "file" } else { "defaults" },
        }
    }
}

/// Bound inputs before decoding them. Follow supported user storage links, but never
/// wait for a pipe writer or consume an unbounded device stream.
pub fn read_regular(path: &std::path::Path, limit: u64) -> std::io::Result<Vec<u8>> {
    use std::{
        fs,
        io::{self, Read},
    };
    fn check(m: fs::Metadata, limit: u64) -> io::Result<()> {
        if !m.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a regular file",
            ));
        }
        if m.len() > limit {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "file exceeds size limit",
            ));
        }
        Ok(())
    }
    check(fs::metadata(path)?, limit)?;
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOCTTY);
    }
    let file = options.open(path)?;
    check(file.metadata()?, limit)?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "file exceeds size limit",
        ));
    }
    Ok(bytes)
}

/// The launcher's arguments and the authenticated wake-up route accept
/// the same finite actions. No command lines or arbitrary URLs.
pub fn app_action(action: &str) -> bool {
    matches!(action, "open" | "settings" | "setup" | "talk" | "fix")
        || action.strip_prefix("setup:").is_some_and(|item| {
            matches!(
                item,
                "chat" | "voice" | "speech" | "files" | "web" | "library" | "photos" | "pictures"
            )
        })
        || action.strip_prefix("chat:").is_some_and(|id| {
            (1..=64).contains(&id.len())
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
}
