//! Loads a single private config snapshot for the daemon. Deserialization preserves dynamic
//! tool arguments and upgrades legacy inputs in memory. Only an absent file uses defaults.
//! An invalid file never produces an actionable snapshot. Loading never writes user data.
mod appearance;
pub use appearance::site_identity;
mod decode;
mod validation;
use crate::schema::*;
use serde::Deserialize;
use std::{io, path::Path};

pub struct Settings {
    pub value: Config,
    pub(crate) from_file: bool,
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
pub fn default_config() -> Config {
    // Fill derived fields exactly as for a partial settings file. No default
    // path refers to a particular user's home. The KDE wire format omits
    // model_order only when no settings file has ever been written.
    let mut config = Config::default();
    config
        .normalize(Path::new("/"))
        .expect("valid built-in settings");
    config.model_order = None;
    config
}
impl Settings {
    pub fn load(path: &Path, home: &Path) -> Checked<Self> {
        match crate::read_regular(path, 8 * 1024 * 1024) {
            Ok(bytes) => Self::parse(&bytes, home),
            Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => Ok(Self {
                value: default_config(),
                from_file: false,
            }),
            Err(e) => Err(format!("could not read config.json: {e}")),
        }
    }
    pub fn parse(bytes: &[u8], home: &Path) -> Checked<Self> {
        let mut value = decode::config(bytes)?;
        value.normalize(home)?;
        Ok(Self {
            value,
            from_file: true,
        })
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
        valid(
            library.books.len() <= 200,
            "library.books may contain at most 200 different books",
        )?;
        if !self.tool_servers.contains_key(&library.server) {
            library.server.clear()
        }
        if library.folders.is_empty() || library.books.is_empty() {
            library.auto_update = false
        }
        valid(
            library.folders.iter().all(|p| Path::new(p).is_absolute()),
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
