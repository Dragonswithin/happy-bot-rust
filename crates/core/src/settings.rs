//! Loads a single private config snapshot for the daemon. Deserialization preserves dynamic
//! tool arguments and upgrades legacy inputs in memory. Missing or invalid files yield safe
//! defaults, with a diagnostic for invalid files. This module never writes user configuration.
mod appearance;
mod validation;
use crate::schema::*;
use serde::Deserialize;
use std::{fs, io, path::Path};

pub struct Settings {
    pub value: Config,
    pub error: String,
}
type Checked<T> = Result<T, String>;
fn valid(ok: bool, message: impl Into<String>) -> Checked<()> {
    if ok { Ok(()) } else { Err(message.into()) }
}
#[derive(Deserialize)]
struct Choices {
    styles: Vec<String>,
    start_buttons: Vec<String>,
    providers: Vec<String>,
    terminals: Vec<String>,
    tool_groups: Vec<String>,
    picture_services: Vec<String>,
    office_suites: Vec<String>,
    index_models: Vec<String>,
}
fn decode(bytes: &[u8], path: &Path) -> Checked<Config> {
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let s = serde_path_to_error::deserialize(&mut de).map_err(|err| {
        let key = err.path().to_string();
        let msg = err.inner().to_string();
        let loc = key.split('.').collect::<Vec<_>>();
        if !err.inner().is_data() {
            return format!("could not read {}: {msg}", path.display());
        }
        if let Some(field) = msg
            .split("unknown field `")
            .nth(1)
            .and_then(|s| s.split('`').next())
        {
            return match loc.as_slice() {
                ["tool_servers", name, ..] => {
                    format!("tool server '{name}': unknown setting '{field}'")
                }
                [group, ..] if *group != field => format!("'{group}': unknown setting '{field}'"),
                _ => format!("unknown setting '{field}'"),
            };
        }
        match loc.as_slice() {
            ["tool_servers", name, "env", ..] => {
                format!("tool server '{name}': 'env' must map names to text values")
            }
            ["tool_servers", name, "enabled"] => {
                format!("tool server '{name}': 'enabled' must be true or false")
            }
            ["voice", "input_engine"] => "Choose a supported speech input.".into(),
            _ => format!("{key}: {msg}"),
        }
    })?;
    de.end()
        .map_err(|e| format!("could not read {}: {e}", path.display()))?;
    Ok(s)
}
pub fn default_config() -> Config {
    serde_json::from_str(include_str!("defaults.json")).expect("typed bundled defaults")
}
impl Settings {
    pub fn load(path: &Path, home: &Path) -> Self {
        let result = match fs::read(path) {
            Ok(bytes) => decode(&bytes, path).and_then(|mut s| {
                s.normalize(home)?;
                Ok(s)
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(default_config()),
            Err(e) => Err(format!("could not read {}: {e}", path.display())),
        };
        match result {
            Ok(value) => Self {
                value,
                error: String::new(),
            },
            Err(error) => Self {
                value: default_config(),
                error,
            },
        }
    }
}
impl Config {
    fn normalize(&mut self, home: &Path) -> Checked<()> {
        let choices: Choices =
            serde_json::from_str(include_str!("entry_defaults.json")).expect("settings choices");
        valid(
            matches!(self.version, 1 | 2),
            "unsupported settings version",
        )?;
        valid(
            (0..=3650).contains(&self.history_days),
            "'history_days' must be a whole number of days from 0 to 3650",
        )?;
        for (name, s) in &mut self.tool_servers {
            s.normalize(name)?
        }
        for (role, r) in &self.roles {
            valid(
                matches!(role.as_str(), "file_search" | "web_search"),
                format!("unknown role '{role}' (known: file_search, web_search)"),
            )?;
            for (k, v) in [("server", &r.server), ("tool", &r.tool)] {
                valid(!v.is_empty(), format!("role '{role}': '{k}' is required"))?
            }
            valid(
                self.tool_servers.contains_key(&r.server),
                format!("role '{role}': tool server '{}' is not set up", r.server),
            )?;
            valid(
                !r.query_argument.is_empty(),
                format!("role '{role}': 'query_argument' must be a name"),
            )?;
        }
        for (name, m) in &mut self.models {
            m.normalize(name, &choices)?
        }
        let routers = self.models.values().filter(|m| m.chat_router).count();
        valid(routers <= 1, "Choose one chat router")?;
        if self.version == 1 && routers > 0 {
            self.auto_rank_models = true
        }
        self.version = 2;
        valid(
            self.active_model.is_empty() || self.models.contains_key(&self.active_model),
            format!(
                "'active_model': model '{}' is not set up",
                self.active_model
            ),
        )?;
        let requested = self.model_order.take().unwrap_or_else(|| {
            if let Some(quick) = self.models.get_mut(&self.agent.quick_model) {
                quick.hand_over_long = true
            }
            if let Some(cap) = &self.agent.monthly_spend_cap {
                for m in self
                    .models
                    .values_mut()
                    .filter(|m| m.priced() && m.monthly_cap.as_f64() == Some(0.))
                {
                    m.monthly_cap = cap.clone()
                }
            }
            vec![
                self.agent.quick_model.clone(),
                self.active_model.clone(),
                self.agent.fallback_model.clone(),
            ]
        });
        let mut ordered = Vec::new();
        for name in std::iter::once(&self.active_model)
            .chain(&requested)
            .chain(self.models.keys())
        {
            if self.models.contains_key(name) && !ordered.contains(name) {
                ordered.push(name.clone())
            }
        }
        self.active_model = ordered.first().cloned().unwrap_or_default();
        self.model_order = Some(ordered);
        for (name, v) in &mut self.folders {
            valid(
                matches!(
                    name.as_str(),
                    "Desktop" | "Documents" | "Downloads" | "Music" | "Pictures" | "Videos"
                ),
                format!("unknown folder '{name}'"),
            )?;
            valid(
                v.starts_with(['/', '~']),
                format!("'folders': {name} must be an absolute path or start with ~"),
            )?;
            *v = validation::path(v, home, false);
        }
        let library = self
            .library
            .get_or_insert_with(|| self.wikipedia.take().map(Library::from).unwrap_or_default());
        validation::unique(&mut library.books);
        validation::unique(&mut library.folders);
        if !self.tool_servers.contains_key(&library.server) {
            library.server.clear()
        }
        if library.folders.is_empty() || library.books.is_empty() {
            library.auto_update = false
        }
        valid(
            library.folders.iter().all(|p| p.starts_with('/')),
            "'library.folders' must be absolute paths",
        )?;
        valid(
            library.books.iter().all(|b| {
                b.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                    && validation::name_valid(b, usize::MAX, false)
            }),
            "'library.books' must be Kiwix book names such as wikipedia_en_all_nopic",
        )?;
        if let Some(reader) = self.tool_servers.get_mut(&library.server)
            && std::iter::once(&reader.command)
                .chain(&reader.args)
                .any(|s| s.contains("openzim-mcp"))
        {
            for (k, v) in [
                ("OPENZIM_MCP_RATE_LIMIT__REQUESTS_PER_SECOND", "200"),
                ("OPENZIM_MCP_RATE_LIMIT__BURST_SIZE", "600"),
            ] {
                reader.env.entry(k.into()).or_insert_with(|| v.into());
            }
        }
        self.agent.normalize(&choices)?;
        validation::features(self, &choices, home)?;
        self.ui.normalize(&choices)
    }
}
impl From<Wikipedia> for Library {
    fn from(w: Wikipedia) -> Self {
        Self {
            server: w.server,
            books: vec![w.book].into_iter().filter(|s| !s.is_empty()).collect(),
            folders: vec![w.folder]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect(),
            auto_update: w.auto_update,
            download_monthly: w.download_monthly.unwrap_or(w.auto_update),
        }
    }
}
