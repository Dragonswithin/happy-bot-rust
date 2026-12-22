//! Persistent Linux settings and their serialized client view. Serde decodes user JSON once
//! at startup, before normalization. Known groups reject unknown keys just as the reference
//! does. Tool arguments retain arbitrary JSON. Secret fields serialize only their presence.
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Number, Value};
use std::collections::BTreeMap as Map;

fn hide_secret<S: Serializer>(value: &str, s: S) -> Result<S::Ok, S::Error> {
    if value.is_empty() {
        s.serialize_str("")
    } else {
        s.serialize_none()
    }
}
fn hide_values<S: Serializer>(map: &Map<String, String>, s: S) -> Result<S::Ok, S::Error> {
    s.collect_map(map.keys().map(|key| (key, None::<()>)))
}
fn null_default<'de, D: serde::Deserializer<'de>, T: Deserialize<'de> + Default>(
    d: D,
) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Approval {
    #[default]
    #[serde(rename = "danger")]
    Danger,
    #[serde(rename = "changes")]
    Changes,
    #[serde(rename = "everything")]
    Everything,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContextPolicy {
    #[default]
    #[serde(rename = "local")]
    Local,
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "any")]
    Any,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputEngine {
    #[default]
    #[serde(rename = "service")]
    Service,
    #[serde(rename = "whisper_cli")]
    Whisper,
    #[serde(rename = "live_dbus")]
    Live,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolRating {
    #[serde(rename = "verified")]
    Verified,
    #[default]
    #[serde(rename = "unknown")]
    Unknown,
    #[serde(rename = "limited")]
    Limited,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FactInput {
    Legacy(String),
    Fact(Fact),
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Fact {
    pub text: String,
    #[serde(default = "yes")]
    pub local_only: bool,
    #[serde(default)]
    pub prompt: String,
}
fn yes() -> bool {
    true
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sound {
    pub enabled: Option<bool>,
    pub theme: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SensorRule {
    Smart(SmartRule),
    Temperature(TemperatureRule),
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmartRule {
    pub enabled: bool,
    pub error_step: u64,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct TemperatureRule {
    pub mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(flatten)]
    pub thresholds: Map<String, Option<Number>>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Window {
    pub app: String,
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Agent {
    pub instructions: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remembered_facts: Option<Vec<FactInput>>,
    pub max_steps: i64,
    pub notify_after_seconds: i64,
    pub command_timeout_seconds: i64,
    pub terminal: String,
    pub disabled_tool_groups: Vec<String>,
    pub confirm_plans: bool,
    pub local_only: bool,
    pub app_context: ContextPolicy,
    pub load_plugins: bool,
    pub serve_tools: bool,
    #[serde(skip_serializing)]
    pub quick_model: String,
    #[serde(skip_serializing)]
    pub fallback_model: String,
    #[serde(skip_serializing)]
    pub monthly_spend_cap: Option<Number>,
}
impl Default for Agent {
    fn default() -> Self {
        const INSTRUCTIONS: &str = "When installing software, use official sources: the distribution's own packages first, \
            then the project's official pre-built packages (for example its Flatpak). Build from source only when \
            nothing pre-built exists or I ask.\n\
            Never install from a third-party build, an unofficial repository or a downloaded install script without \
            asking me first: say who publishes it and why the official sources did not work, then wait for my answer.\n\
            Never stop or kill a program you started for me unless I ask.";
        Self {
            instructions: INSTRUCTIONS.into(),
            remembered_facts: None,
            max_steps: 40,
            notify_after_seconds: 60,
            command_timeout_seconds: 60,
            terminal: "".into(),
            disabled_tool_groups: Default::default(),
            confirm_plans: false,
            local_only: false,
            app_context: Default::default(),
            load_plugins: false,
            serve_tools: false,
            quick_model: "".into(),
            fallback_model: "".into(),
            monthly_spend_cap: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ui {
    pub robot_mascot: bool,
    pub robot_style: String,
    pub mascot_animations: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub robot_sounds: Option<bool>,
    pub mascot_nudges: bool,
    pub notify_temperature: bool,
    pub notify_smart: bool,
    pub sensor_rules: Map<String, SensorRule>,
    pub nudge_battery: bool,
    pub nudge_disk: bool,
    pub nudge_restart: bool,
    pub nudge_updates: bool,
    pub sounds_follow_mascot: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_sounds: Option<Map<String, Sound>>,
    pub popup_width: i64,
    pub popup_height: i64,
    pub search_bookmarks: bool,
    pub search_history: bool,
    pub panel_popup_x: i64,
    pub panel_popup_y: i64,
    pub floating_popup_x: i64,
    pub floating_popup_y: i64,
    pub web_pins: Vec<String>,
    pub web_hidden: Vec<String>,
    pub floating_docked: bool,
    pub floating_size: i64,
    pub floating_opacity: i64,
    pub floating_x: i64,
    pub floating_y: i64,
    /// Opens the search bar on Windows, as `Ctrl+Alt+Space`. Empty for none. On Linux
    /// the desktop keeps the shortcut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_shortcut: Option<String>,
    pub storage_setup_complete: bool,
    pub first_run_skipped: bool,
    pub imported: Vec<String>,
    pub start_screen: Vec<String>,
    pub start_screen_places: Map<String, [i64; 4]>,
    pub start_greeting: bool,
    pub start_field: bool,
    pub start_model_picker: bool,
    pub start_grid: [i64; 2],
    pub clock_zones: Vec<String>,
    #[serde(skip_serializing)]
    pub instant_delay_ms: Option<serde::de::IgnoredAny>,
    #[serde(skip_serializing)]
    pub instant_min_chars: Option<serde::de::IgnoredAny>,
    #[serde(skip_serializing)]
    pub instant_results: Option<serde::de::IgnoredAny>,
    #[serde(skip_serializing)]
    pub instant_search: Option<serde::de::IgnoredAny>,
    #[serde(skip_serializing)]
    pub start_screen_sizes: Option<serde::de::IgnoredAny>,
}
impl Default for Ui {
    fn default() -> Self {
        Self {
            robot_mascot: true,
            robot_style: "pip".into(),
            mascot_animations: true,
            robot_sounds: None,
            mascot_nudges: true,
            notify_temperature: true,
            notify_smart: true,
            sensor_rules: Default::default(),
            nudge_battery: true,
            nudge_disk: true,
            nudge_restart: true,
            nudge_updates: true,
            sounds_follow_mascot: true,
            event_sounds: None,
            popup_width: 30,
            popup_height: 26,
            search_bookmarks: false,
            search_history: false,
            panel_popup_x: -1,
            panel_popup_y: -1,
            floating_popup_x: -1,
            floating_popup_y: -1,
            web_pins: Default::default(),
            web_hidden: Default::default(),
            floating_docked: false,
            floating_size: 100,
            floating_opacity: 40,
            floating_x: -1,
            floating_y: -1,
            search_shortcut: None,
            storage_setup_complete: false,
            first_run_skipped: false,
            imported: Default::default(),
            start_screen: vec![
                "files".into(),
                "web".into(),
                "calculate".into(),
                "help".into(),
                "calendar".into(),
            ],
            start_screen_places: Default::default(),
            start_greeting: true,
            start_field: true,
            start_model_picker: true,
            start_grid: [4, 4],
            clock_zones: Default::default(),
            instant_delay_ms: None,
            instant_min_chars: None,
            instant_results: None,
            instant_search: None,
            start_screen_sizes: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Voice {
    pub enabled: bool,
    pub base_url: String,
    pub model: String,
    pub language: String,
    pub input_engine: InputEngine,
    pub whisper_model: String,
    #[serde(serialize_with = "hide_secret")]
    pub api_key: String,
    pub speech_engine: String,
    pub dispatcher_voice: String,
    pub piper_model: String,
    pub piper_speaker: i64,
    pub hands_free: bool,
}
impl Default for Voice {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: "".into(),
            model: "".into(),
            language: "en".into(),
            input_engine: Default::default(),
            whisper_model: "".into(),
            api_key: "".into(),
            speech_engine: "dispatcher".into(),
            dispatcher_voice: "".into(),
            piper_model: "".into(),
            piper_speaker: 0,
            hands_free: false,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Personal {
    pub notes_file: String,
    pub todo_file: String,
}
impl Default for Personal {
    fn default() -> Self {
        Self {
            notes_file: "".into(),
            todo_file: "".into(),
        }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Photos {
    pub enabled: bool,
    pub source: String,
    pub folders: Vec<String>,
    pub url: String,
    #[serde(serialize_with = "hide_secret")]
    pub api_key: String,
    pub library_folder: String,
}
impl Default for Photos {
    fn default() -> Self {
        Self {
            enabled: false,
            source: "immich".into(),
            folders: Default::default(),
            url: "".into(),
            api_key: "".into(),
            library_folder: "".into(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pictures {
    pub enabled: bool,
    pub service: String,
    pub url: String,
    #[serde(serialize_with = "hide_secret")]
    pub api_key: String,
    pub model: String,
    pub own_server: bool,
    pub price: f64,
    pub monthly_cap: f64,
    pub family_safe: bool,
    pub quality: String,
    pub avoid_text: bool,
    pub detailed_prompts: bool,
}
impl Default for Pictures {
    fn default() -> Self {
        Self {
            enabled: false,
            service: "local".into(),
            url: "".into(),
            api_key: "".into(),
            model: "".into(),
            own_server: true,
            price: Default::default(),
            monthly_cap: Default::default(),
            family_safe: true,
            quality: "standard".into(),
            avoid_text: true,
            detailed_prompts: true,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Office {
    pub suite: String,
}
impl Default for Office {
    fn default() -> Self {
        Self { suite: "".into() }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Home {
    pub url: String,
    #[serde(serialize_with = "hide_secret")]
    pub token: String,
}
impl Default for Home {
    fn default() -> Self {
        Self {
            url: "".into(),
            token: "".into(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SemanticSearch {
    pub folders: Vec<String>,
    pub model: String,
    pub ocr: bool,
    pub max_file_mb: i64,
    pub max_chars: i64,
}
impl Default for SemanticSearch {
    fn default() -> Self {
        Self {
            folders: Default::default(),
            model: "".into(),
            ocr: true,
            max_file_mb: 0,
            max_chars: 5000000,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Library {
    pub server: String,
    pub folders: Vec<String>,
    pub books: Vec<String>,
    pub auto_update: bool,
    pub download_monthly: bool,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            server: "".into(),
            folders: Default::default(),
            books: Default::default(),
            auto_update: false,
            download_monthly: false,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wikipedia {
    pub server: String,
    pub folder: String,
    pub book: String,
    pub auto_update: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_monthly: Option<bool>,
}
impl Default for Wikipedia {
    fn default() -> Self {
        Self {
            server: "".into(),
            folder: "".into(),
            book: "".into(),
            auto_update: false,
            download_monthly: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Storage {
    pub large_downloads: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archives: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pictures: Option<String>,
}
impl Default for Storage {
    fn default() -> Self {
        Self {
            large_downloads: "".into(),
            models: None,
            archives: None,
            pictures: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dav {
    pub url: String,
    pub user: String,
    #[serde(serialize_with = "hide_secret")]
    pub password: String,
    pub calendars: Vec<String>,
    pub address_books: Vec<String>,
    pub default_calendar: String,
    pub certificate: String,
}
impl Default for Dav {
    fn default() -> Self {
        Self {
            url: "".into(),
            user: "".into(),
            password: "".into(),
            calendars: Default::default(),
            address_books: Default::default(),
            default_calendar: "".into(),
            certificate: "".into(),
        }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mail {
    pub read_only: bool,
    pub address: String,
    pub imap_host: String,
    pub imap_port: i64,
    pub imap_security: String,
    pub smtp_host: String,
    pub smtp_port: i64,
    pub smtp_security: String,
    pub user: String,
    #[serde(serialize_with = "hide_secret")]
    pub password: String,
    pub drafts_folder: String,
}
impl Default for Mail {
    fn default() -> Self {
        Self {
            read_only: false,
            address: "".into(),
            imap_host: "".into(),
            imap_port: 993,
            imap_security: "ssl".into(),
            smtp_host: "".into(),
            smtp_port: 465,
            smtp_security: "ssl".into(),
            user: "".into(),
            password: "".into(),
            drafts_folder: "".into(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[derive(Default)]
pub struct Pim {
    #[serde(deserialize_with = "null_default")]
    pub dav: Dav,
    #[serde(deserialize_with = "null_default")]
    pub mail: Mail,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Role {
    pub server: String,
    pub tool: String,
    pub query_argument: String,
    pub arguments: Map<String, Value>,
}
impl Default for Role {
    fn default() -> Self {
        Self {
            server: "".into(),
            tool: "".into(),
            query_argument: "query".into(),
            arguments: Default::default(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ToolServer {
    pub command: String,
    pub url: String,
    #[serde(serialize_with = "hide_values")]
    pub headers: Map<String, String>,
    pub args: Vec<String>,
    #[serde(serialize_with = "hide_values")]
    pub env: Map<String, String>,
    pub enabled: bool,
    pub read_only: bool,
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    pub on_demand: bool,
    pub approve_each_call: bool,
    pub description: String,
}
impl Default for ToolServer {
    fn default() -> Self {
        Self {
            command: "".into(),
            url: "".into(),
            headers: Default::default(),
            args: Default::default(),
            env: Default::default(),
            enabled: true,
            read_only: false,
            tools: None,
            on_demand: false,
            approve_each_call: true,
            description: "".into(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Routine {
    pub request: String,
    pub schedule: String,
    pub watch_folder: String,
    pub drive_label: String,
    pub on_network: String,
    pub battery_below: i64,
    pub on_device: String,
    pub on_battery_power: bool,
    pub on_display: String,
    pub at_login: bool,
    pub enabled: bool,
}
impl Default for Routine {
    fn default() -> Self {
        Self {
            request: "".into(),
            schedule: "".into(),
            watch_folder: "".into(),
            drive_label: "".into(),
            on_network: "".into(),
            battery_below: 0,
            on_device: "".into(),
            on_battery_power: false,
            on_display: "".into(),
            at_login: false,
            enabled: true,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Profile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolRating>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer_failed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_text_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warm_first_text_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cold_first_text_ms: Option<i64>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Model {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    #[serde(serialize_with = "hide_secret")]
    pub api_key: String,
    #[serde(serialize_with = "hide_values")]
    pub headers: Map<String, String>,
    pub context_window: i64,
    pub vision: bool,
    pub input_price: Number,
    pub output_price: Number,
    pub monthly_cap: Number,
    pub routing_profile: Profile,
    pub free_to_use: bool,
    pub own_server: bool,
    pub chat_router: bool,
    pub routing_hint: String,
    pub thinking: String,
    pub max_reply_tokens: i64,
    pub hand_over_long: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_read_price: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_write_price: Option<Number>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            provider: "".into(),
            base_url: "".into(),
            model: "".into(),
            api_key: "".into(),
            headers: Default::default(),
            context_window: 0,
            vision: false,
            input_price: 0.into(),
            output_price: 0.into(),
            monthly_cap: 0.into(),
            routing_profile: Default::default(),
            free_to_use: false,
            own_server: false,
            chat_router: false,
            routing_hint: "".into(),
            thinking: "".into(),
            max_reply_tokens: 0,
            hand_over_long: false,
            cache_read_price: None,
            cache_write_price: None,
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub version: i64,
    pub tool_servers: Map<String, ToolServer>,
    pub roles: Map<String, Role>,
    pub models: Map<String, Model>,
    pub active_model: String,
    pub auto_rank_models: bool,
    pub approval_policy: Approval,
    pub skynet_mode: bool,
    pub folders: Map<String, String>,
    pub history_days: i64,
    pub agent: Agent,
    pub routines: Map<String, Routine>,
    pub layouts: Map<String, Vec<Window>>,
    pub personal: Personal,
    pub ui: Ui,
    pub voice: Voice,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<Library>,
    #[serde(deserialize_with = "null_default")]
    pub storage: Storage,
    #[serde(deserialize_with = "null_default")]
    pub photos: Photos,
    #[serde(deserialize_with = "null_default")]
    pub pictures: Pictures,
    pub office: Office,
    pub pim: Pim,
    pub home: Home,
    pub semantic_search: SemanticSearch,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_order: Option<Vec<String>>,
    #[serde(skip_serializing)]
    pub wikipedia: Option<Wikipedia>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            version: 2,
            tool_servers: Default::default(),
            roles: Default::default(),
            models: Default::default(),
            active_model: "".into(),
            auto_rank_models: true,
            approval_policy: Default::default(),
            skynet_mode: false,
            folders: Default::default(),
            history_days: 30,
            agent: Default::default(),
            routines: Default::default(),
            layouts: Default::default(),
            personal: Default::default(),
            ui: Default::default(),
            voice: Default::default(),
            library: None,
            storage: Default::default(),
            photos: Default::default(),
            pictures: Default::default(),
            office: Default::default(),
            pim: Default::default(),
            home: Default::default(),
            semantic_search: Default::default(),
            model_order: None,
            wikipedia: None,
        }
    }
}
