//! Instant-search policy, protocol types and input normalization. Inspecting a
//! role is pure. Only an explicit search can contact a configured server.
mod candidates;
pub mod served;
use crate::{
    models::loopback,
    schema::{Config, Role, ToolServer},
};
pub use candidates::{Candidate, extract};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

pub const MAX_HITS: usize = 20;
pub fn query(text: &str) -> String {
    text.trim().chars().take(500).collect()
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Problem {
    pub code: &'static str,
    pub error: &'static str,
}
impl Problem {
    pub const fn new(code: &'static str, error: &'static str) -> Self {
        Self { code, error }
    }
    pub const fn invalid(error: &'static str) -> Self {
        Self::new("invalid", error)
    }
    pub const fn failed(error: &'static str) -> Self {
        Self::new("tool_failed", error)
    }
}
pub type Outcome<T> = Result<T, Problem>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    Baloo,
    Plocate,
    Windows,
    Folders,
    Stdio,
    Http,
    Searxng,
}
impl Backend {
    /// The file index with this name in the settings (`--index NAME`).
    pub fn index(name: &str) -> Option<Self> {
        Some(match name {
            "kde" => Self::Baloo,
            "locate" => Self::Plocate,
            "windows" => Self::Windows,
            "folders" => Self::Folders,
            _ => return None,
        })
    }
    /// Whether Happy Bot reads this index itself, without another program.
    pub fn in_process(self) -> bool {
        matches!(self, Self::Windows | Self::Folders)
    }
}

pub struct Source<'a> {
    pub role: &'a Role,
    pub server: &'a ToolServer,
    pub backend: Backend,
    pub local_only: bool,
}

impl<'a> Source<'a> {
    pub fn files(config: &'a Config) -> Outcome<Self> {
        Self::inspect(config, "file_search")
    }
    pub fn web(config: &'a Config) -> Outcome<Self> {
        Self::inspect(config, "web_search")
    }
    fn inspect(config: &'a Config, name: &str) -> Outcome<Self> {
        let role = config.roles.get(name).ok_or(Problem::new(
            "not_configured",
            if name == "file_search" {
                "Choose a file index in Happy Bot settings."
            } else {
                "Web search is not set up."
            },
        ))?;
        let server = config.tool_servers.get(&role.server).ok_or(Problem::new(
            "not_configured",
            "Choose a configured search server.",
        ))?;
        if !server.enabled {
            return Err(Problem::new(
                "disabled",
                "The configured search server is disabled.",
            ));
        }
        if !server.read_only
            || server
                .tools
                .as_ref()
                .is_some_and(|v| !v.contains(&role.tool))
        {
            return Err(Problem::new(
                "not_allowed",
                "Choose an allowed read-only search tool.",
            ));
        }
        let local_only = config.agent.local_only;
        if local_only && (name == "web_search" || !server.url.is_empty() && !loopback(&server.url))
        {
            return Err(Problem::new(
                "local_only",
                "Local Only blocks this search service.",
            ));
        }
        let backend = if !server.url.is_empty() {
            let url = url::Url::parse(&server.url)
                .map_err(|_| Problem::invalid("Invalid search server URL."))?;
            if url.host().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.port() == Some(0)
                || server.url.contains(['\\', '\n', '\r'])
                || url.fragment().is_some()
            {
                return Err(Problem::invalid("Invalid search server URL."));
            }
            Backend::Http
        } else if Path::new(&server.command)
            .file_name()
            .is_some_and(|v| v == "happy-bot")
        {
            match server.args.as_slice() {
                [cmd, option, address]
                    if name == "web_search"
                        && cmd == "web-search-serve"
                        && option == "--searxng"
                        && role.tool == "search"
                        && role.query_argument == "query"
                        && url::Url::parse(address).is_ok_and(|u| {
                            matches!(u.scheme(), "http" | "https")
                                && u.has_host()
                                && u.password().is_none()
                                && u.username().is_empty()
                                && u.fragment().is_none()
                                && u.query().is_none()
                        }) =>
                {
                    Backend::Searxng
                }
                [cmd, option, index]
                    if name == "file_search"
                        && cmd == "file-index-serve"
                        && option == "--index"
                        && role.tool == "find_files"
                        && role.query_argument == "query" =>
                {
                    Backend::index(index)
                        .ok_or(Problem::invalid("Choose a supported file index."))?
                }
                _ => return Err(Problem::invalid("Choose a supported Happy Bot file index.")),
            }
        } else {
            Backend::Stdio
        };
        Ok(Self {
            role,
            server,
            backend,
            local_only,
        })
    }
    pub fn arguments(&self, text: &str) -> Value {
        let mut values = self.role.arguments.clone();
        values.insert(self.role.query_argument.clone(), json!(text));
        json!({"name":self.role.tool,"arguments":values})
    }
    pub fn limit(&self, requested: usize) -> usize {
        self.role
            .arguments
            .get("limit")
            .and_then(Value::as_u64)
            .map_or(requested, |n| {
                requested.min(n.clamp(1, MAX_HITS as u64) as usize)
            })
    }
}

#[derive(Serialize)]
pub struct Services {
    file_search: Service,
    web_search: Service,
}
#[derive(Serialize)]
struct Service {
    configured: bool,
    eligible: bool,
    checked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    backend: Option<Backend>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<Problem>,
}
impl Services {
    pub fn inspect(config: &Config) -> Self {
        let inspect = |role: &str| {
            let source = Source::inspect(config, role);
            Service {
                configured: config.roles.contains_key(role),
                eligible: source.is_ok(),
                checked: false,
                backend: source.as_ref().ok().map(|s| s.backend),
                problem: source.err(),
            }
        };
        Self {
            file_search: inspect("file_search"),
            web_search: inspect("web_search"),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    File,
    Folder,
}
#[derive(Clone, Serialize)]
pub struct Hit {
    pub id: String,
    pub title: String,
    pub location: String,
    pub snippet: String,
    pub kind: Kind,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ActionType {
    Open,
    Launch,
    Settings,
    Command,
    Copy,
    Character,
    Reveal,
    Bookmark,
    Visited,
    Ask,
}
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Action {
    #[serde(rename = "type")]
    pub kind: ActionType,
    pub target: String,
}
#[derive(Clone, Serialize)]
pub struct Quick {
    pub id: String,
    pub kind: &'static str,
    pub title: String,
    pub subtitle: String,
    pub icon: String,
    pub action: Action,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;
    fn config(server: Value, local_only: bool) -> Config {
        let input = json!({
            "agent":{"local_only":local_only},
            "tool_servers":{"catalog":server},
            "roles":{"file_search":{"server":"catalog","tool":"list","query_argument":"term",
                "arguments":{"term":"old","limit":4,"root":{"parts":[0,"a"]}}}}
        });
        Settings::parse(input.to_string().as_bytes(), Path::new("/fake-home"))
            .unwrap()
            .value
    }
    #[test]
    fn checks_roles_without_contacting_a_service() {
        for (entry, expected) in [
            (json!({"command":"catalog"}), "not_allowed"),
            (
                json!({"command":"catalog","enabled":false,"read_only":true}),
                "disabled",
            ),
            (
                json!({"command":"catalog","tools":[],"read_only":true}),
                "not_allowed",
            ),
            (
                json!({"url":"https://index.invalid","read_only":true}),
                "local_only",
            ),
            (json!({"url":"http://127.1","read_only":true}), "local_only"),
        ] {
            let cfg = config(entry, true);
            assert_eq!(Source::files(&cfg).err().unwrap().code, expected);
            let info = Services::inspect(&cfg);
            assert!(
                info.file_search.configured
                    && !info.file_search.checked
                    && !info.file_search.eligible
            );
        }
    }
    #[test]
    fn keeps_typed_arguments_and_replaces_only_the_query() {
        let cfg = config(
            json!({"url":"http://127.0.0.1:1234/mcp","read_only":true,"tools":["list"]}),
            true,
        );
        let source = Source::files(&cfg).unwrap();
        assert_eq!(
            source.arguments("café"),
            json!({"name":"list","arguments":{
            "term":"café","limit":4,"root":{"parts":[0,"a"]}}})
        );
        assert_eq!(source.limit(8), 4);
        assert_eq!(source.limit(2), 2);
    }
}
