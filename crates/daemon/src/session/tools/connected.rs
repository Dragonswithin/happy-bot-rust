//! Tools of connected apps for a chat (`mcp_bridge.mcp_tools` and
//! `on_demand_tools`). Each enabled server's tools are bridged under
//! `server__tool` names, described with their role and bounded; an
//! on-demand server is reached through `use_app_tool`. `list_app_tools`
//! lists every connection: servers, on-demand servers and the built-in
//! accounts whose tools the chat offers (`listing::NATIVE`). Tool lists are
//! cached per server configuration, as the reference keeps one session per
//! server. Model-visible names stay separate from the server and original
//! tool names, and a settings change invalidates the binding before a
//! pending call can run.
mod listing;

use super::{Fault, Result, Value, json};
use crate::session::{
    Session, app_servers,
    search::{self, mcp},
};
use happy_bot_core::{
    Settings, loopback,
    schema::{Config, ToolServer},
};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, LazyLock, Mutex},
};

#[derive(Default)]
pub(in crate::session) struct Connected {
    snapshot: Option<Arc<Settings>>,
    /// Model name -> (server, tool) of each bridged tool.
    tools: BTreeMap<String, (String, String)>,
    specs: Vec<Value>,
    /// The bridged tool names of each directly listed server.
    direct: BTreeMap<String, Vec<String>>,
    /// `(server, description)` of each on-demand server, sorted.
    on_demand: Vec<(String, String)>,
    /// Built-in accounts whose tools the chat offers, with those specs.
    accounts: Vec<(&'static str, &'static str, Vec<Value>)>,
    dry: bool,
    pub warnings: Vec<String>,
}
fn allowed(c: &Config, server: &str, tool: &str) -> bool {
    c.tool_servers.get(server).is_some_and(|entry| {
        entry.enabled
            && entry
                .tools
                .as_ref()
                .is_none_or(|names| names.iter().any(|n| n == tool))
            && !(c.agent.local_only
                && (!entry.url.is_empty() && !loopback(&entry.url)
                    || c.roles
                        .get("web_search")
                        .is_some_and(|r| r.server == server && r.tool == tool)))
    })
}
/// The model-visible name of `tool` on `server` (`mcp_bridge.bridged_name`).
pub(in crate::session) fn alias(server: &str, tool: &str) -> String {
    format!("{server}__{tool}")
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}
/// Whether a call to a server that is not an application needs approval.
fn dangerous(args: &Value) -> bool {
    match args {
        Value::String(s) => Path::new(s).is_absolute() && Path::new(s).is_file(),
        Value::Array(a) => a.iter().any(dangerous),
        Value::Object(map) => map.iter().any(|(k, v)| {
            matches!(k.as_str(), "replace" | "overwrite" | "delete") && v == true || dangerous(v)
        }),
        _ => false,
    }
}
/// The tool's schema when it describes an object, else an empty one.
fn schema(tool: &Value) -> Value {
    if tool["inputSchema"].is_object() && tool["inputSchema"]["type"] == "object" {
        tool["inputSchema"].clone()
    } else {
        json!({"type":"object","properties":{},"required":[]})
    }
}
fn unavailable() -> Fault {
    Fault::denied("The connected tool or its settings have changed. Please try again.")
}
/// Said instead of a picture, which a tool result cannot carry to the model.
const PICTURE: &str = "(The app also returned a picture, which cannot be shown here. To show it to the user, export it to a file and open that file.)";
/// The text a call returned (`mcp_bridge._make_handler`).
fn text(result: Value) -> Result<String> {
    let body = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["type"] == "text" || c["type"].is_null())
        .map(|c| c["text"].as_str().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n");
    let text = if body.trim().is_empty() && !result["structuredContent"].is_null() {
        crate::session::context::python_json(&result["structuredContent"])
    } else {
        body
    };
    let pictures = result["content"]
        .as_array()
        .is_some_and(|parts| parts.iter().any(|c| c["type"] == "image"));
    let text = if pictures {
        format!("{text}\n{PICTURE}").trim().to_owned()
    } else {
        text
    };
    if result["isError"] == true {
        return Err(Fault::failed(if text.is_empty() {
            "the tool reported an error".to_owned()
        } else {
            text
        }));
    }
    Ok(text)
}
/// The servers' tool lists, by the server's settings (`McpSession.list_tools`).
static LISTS: LazyLock<Mutex<BTreeMap<String, Vec<Value>>>> = LazyLock::new(Default::default);
/// `server`'s tools, read once per configuration.
async fn tools_of(entry: &ToolServer, offline: bool) -> Result<Vec<Value>> {
    let key = format!("{offline}:{}", json!(entry));
    if let Some(found) = LISTS.lock().unwrap().get(&key) {
        return Ok(found.clone());
    }
    let found = mcp::list(entry, offline).await?;
    LISTS.lock().unwrap().insert(key, found.clone());
    Ok(found)
}
impl Connected {
    pub async fn load(s: &Session, dry: bool) -> Self {
        let snapshot = s.settings();
        let c = &snapshot.value;
        app_servers::retain(c);
        let mut out = Self {
            snapshot: Some(snapshot.clone()),
            dry,
            ..Default::default()
        };
        let mut jobs = vec![];
        for (server, entry) in &c.tool_servers {
            if !entry.enabled
                || (dry && !entry.read_only)
                || (c.agent.local_only && !entry.url.is_empty() && !loopback(&entry.url))
            {
                continue;
            }
            if Path::new(&entry.command)
                .file_name()
                .is_some_and(|n| n == "happy-bot")
                && mcp::internal(entry).is_none()
            {
                // Never recursively call this session's own exported tool
                // catalog (`happy-bot mcp-serve`). Its search servers are
                // bridged and answered in the daemon (`search::served`).
                continue;
            }
            if entry.on_demand {
                out.on_demand
                    .push((server.clone(), entry.description.clone()));
                continue;
            }
            jobs.push(async move { (server, tools_of(entry, c.agent.local_only).await) });
        }
        let roles = c
            .roles
            .iter()
            .map(|(role, r)| ((r.server.as_str(), r.tool.as_str()), role.as_str()))
            .collect::<BTreeMap<_, _>>();
        let mut jobs = jobs.into_iter();
        while jobs.len() > 0 {
            for (server, response) in futures_util::future::join_all(jobs.by_ref().take(4)).await {
                let Ok(tools) = response else {
                    out.warnings
                        .push(format!("Could not list tools from {server}."));
                    continue;
                };
                let names = out.direct.entry(server.clone()).or_default();
                for tool in tools {
                    let name = tool["name"].as_str().unwrap_or_default();
                    // As the reference, a tool is never dropped for what its
                    // description says; stored values are hidden in what a
                    // model reads (`context::prepare`) and refused in calls.
                    if !allowed(c, server, name) {
                        continue;
                    }
                    let model_name = alias(server, name);
                    if out.tools.contains_key(&model_name)
                        || super::CATALOG.get(&model_name).is_some_and(|_| {
                            !matches!(model_name.as_str(), "index__search" | "web__search")
                        })
                    {
                        out.warnings
                            .push(format!("Skipped duplicate tool {model_name}."));
                        continue;
                    }
                    let own = tool["description"].as_str().unwrap_or_default().trim();
                    let mut description = if own.is_empty() { name } else { own }.to_owned();
                    match roles.get(&(server.as_str(), name)) {
                        Some(&"file_search") => description.insert_str(
                            0,
                            "Preferred tool for finding the user's local files and documents. ",
                        ),
                        Some(&"web_search") => description
                            .insert_str(0, "Preferred tool for current information from the web. "),
                        _ => {}
                    }
                    let description = description.chars().take(1000).collect::<String>();
                    out.specs.push(json!({"name":model_name,"description":description,"parameters":schema(&tool)}));
                    names.push(model_name.clone());
                    out.tools
                        .insert(model_name, (server.clone(), name.to_string()));
                }
            }
        }
        out
    }
    /// Add the bridged tools and, when any connection exists, the discovery
    /// tools to a request's `specs` (the built-in tools it offers).
    pub fn extend(&mut self, specs: &mut Vec<Value>) {
        self.accounts = listing::NATIVE
            .iter()
            .filter_map(|(app, label, names)| {
                let members = specs
                    .iter()
                    .filter(|s| names.iter().any(|n| s["name"] == *n))
                    .cloned()
                    .collect::<Vec<_>>();
                (!members.is_empty()).then_some((*app, *label, members))
            })
            .collect();
        // The reference offers these after the connected apps' tools.
        let late = specs
            .iter()
            .filter(|s| super::order::LATE.iter().any(|n| s["name"] == *n))
            .cloned()
            .collect::<Vec<_>>();
        specs.retain(|s| !super::order::LATE.iter().any(|n| s["name"] == *n));
        specs.extend(self.specs.iter().cloned());
        if self.direct.is_empty() && self.on_demand.is_empty() && self.accounts.is_empty() {
            specs.extend(late);
            return;
        }
        let servers = if self.dry {
            vec![]
        } else {
            self.on_demand.iter().map(|(s, _)| s.clone()).collect()
        };
        specs.extend(listing::specs(&servers, &listing::named(&self.on_demand)));
        specs.extend(late);
    }
    /// `list_app_tools`: the connections, or one app's operations.
    async fn list(&self, c: &Config, app: &str, search: &str) -> Result<String> {
        let label = |app: &str| self.accounts.iter().find(|(a, _, _)| *a == app);
        if app.is_empty() {
            let mut apps = self
                .direct
                .keys()
                .map(String::as_str)
                .chain(self.on_demand.iter().map(|(s, _)| s.as_str()))
                .chain(self.accounts.iter().map(|(a, _, _)| *a))
                .collect::<Vec<_>>();
            apps.sort();
            apps.dedup();
            let mut rows = vec![];
            for name in apps {
                let (description, tools) = if let Some((_, label, members)) = label(name) {
                    (*label, members.clone())
                } else {
                    let tools = self
                        .specs
                        .iter()
                        .filter(|v| {
                            self.direct
                                .get(name)
                                .is_some_and(|d| d.iter().any(|n| v["name"] == *n))
                        })
                        .cloned()
                        .collect::<Vec<_>>();
                    (c.tool_servers[name].description.as_str(), tools)
                };
                let words = tools
                    .iter()
                    .map(|t| {
                        format!(
                            "{} {}",
                            t["name"].as_str().unwrap_or_default(),
                            t["description"].as_str().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>();
                let mut fields = vec![name, description];
                fields.extend(words.iter().map(String::as_str));
                if !listing::matches(search, &fields) {
                    continue;
                }
                rows.push((name, description, tools));
            }
            let rows = rows
                .iter()
                .map(|(name, description, tools)| listing::Connection {
                    app: name,
                    description,
                    account: label(name)
                        .map(|_| tools.iter().filter_map(|t| t["name"].as_str()).collect()),
                    on_demand: self.on_demand.iter().any(|(s, _)| s == name),
                    tool_count: tools.len(),
                })
                .collect::<Vec<_>>();
            return Ok(listing::connections(&rows, search));
        }
        let as_listed = |v: &Value| json!({"name":v["name"],"description":v["description"],"inputSchema":v["parameters"]});
        let (found, on_demand) = if let Some((_, _, members)) = label(app) {
            (members.iter().map(as_listed).collect(), false)
        } else if let Some(names) = self.direct.get(app) {
            let found = self
                .specs
                .iter()
                .filter(|v| names.iter().any(|n| v["name"] == *n))
                .map(as_listed)
                .collect();
            (found, false)
        } else if self.on_demand.iter().any(|(s, _)| s == app) {
            (self.listed(c, app).await?, true)
        } else {
            return Err(Fault::invalid(format!(
                "No app '{app}'. Call list_app_tools with no arguments to see the available connections."
            )));
        };
        let guide = c
            .tool_servers
            .get(app)
            .map(|entry| app_servers::guide(entry, c.agent.local_only))
            .unwrap_or_default();
        Ok(listing::operations(app, on_demand, &guide, &found, search))
    }
    /// An on-demand server's permitted tools.
    async fn listed(&self, c: &Config, server: &str) -> Result<Vec<Value>> {
        Ok(tools_of(&c.tool_servers[server], c.agent.local_only)
            .await?
            .into_iter()
            .filter(|tool| {
                tool["name"]
                    .as_str()
                    .is_some_and(|name| allowed(c, server, name))
            })
            .collect())
    }
    fn binding<'a>(&'a self, name: &str, args: &'a Value) -> Option<(&'a str, &'a str)> {
        if name == "use_app_tool" {
            return Some((args["app"].as_str()?, args["tool"].as_str()?));
        }
        self.tools
            .get(name)
            .map(|(server, tool)| (server.as_str(), tool.as_str()))
    }
    /// The sources card for a call to the web search role's tool.
    pub fn card(&self, name: &str, text: &str) -> Option<Value> {
        let (server, tool) = self.tools.get(name)?;
        let role = self.snapshot.as_ref()?.value.roles.get("web_search")?;
        (role.server == *server && role.tool == *tool)
            .then(|| search::served::web_card(text))
            .flatten()
    }
    pub fn risk(&self, name: &str, args: &Value) -> Option<(&'static str, bool)> {
        let (server, tool) = self.binding(name, args)?;
        let entry = &self.snapshot.as_ref()?.value.tool_servers.get(server)?;
        let inner = if name == "use_app_tool" {
            &args["arguments"]
        } else {
            args
        };
        Some(if entry.read_only {
            ("read", entry.approve_each_call)
        } else if entry.approve_each_call
            || app_servers::needs_approval(entry, tool, inner).unwrap_or_else(|| dangerous(args))
        {
            ("danger", true)
        } else {
            ("change", false)
        })
    }
    pub async fn run(&mut self, s: &Session, name: &str, args: &Value) -> Result<String> {
        let snapshot = self
            .snapshot
            .clone()
            .filter(|v| Arc::ptr_eq(v, &s.settings()))
            .ok_or_else(unavailable)?;
        let c = &snapshot.value;
        if name == "list_app_tools" {
            let app = args["app"].as_str().unwrap_or_default();
            let search = args["search"].as_str().unwrap_or_default().trim();
            return self.list(c, app, search).await;
        }
        let mut inner = args.clone();
        let (server, tool) = if name == "use_app_tool" {
            let server = args["app"].as_str().unwrap_or_default();
            if !self.on_demand.iter().any(|(s, _)| s == server) {
                let apps = self
                    .on_demand
                    .iter()
                    .map(|(s, _)| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(Fault::invalid(format!(
                    "no app '{server}'; the apps are: {apps}"
                )));
            }
            let tool = args["tool"].as_str().unwrap_or_default();
            inner = match args.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(v) if v.is_object() => v.clone(),
                Some(_) => {
                    return Err(Fault::invalid(
                        "arguments must be an object of the tool's arguments",
                    ));
                }
            };
            if !self
                .listed(c, server)
                .await?
                .iter()
                .any(|t| t["name"] == tool)
            {
                return Err(Fault::invalid(format!(
                    "{server} has no tool '{tool}'; list_app_tools shows its tools"
                )));
            }
            (server.to_owned(), tool.to_owned())
        } else {
            let (server, tool) = self.binding(name, args).ok_or_else(unavailable)?;
            (server.to_owned(), tool.to_owned())
        };
        if !allowed(c, &server, &tool) {
            return Err(unavailable());
        }
        let entry = &c.tool_servers[&server];
        if let Some(kind) = mcp::internal(entry) {
            return search::served::run(s, entry, kind, &inner).await;
        }
        let params = json!({"name":tool,"arguments":inner});
        if search::private_arguments(&params, &|v| {
            search::private(v, c, &s.token, !c.agent.local_only)
        }) {
            return Err(Fault::denied(
                "The tool arguments contain private Happy Bot data.",
            ));
        }
        text(mcp::invoke(entry, c.agent.local_only, params).await?)
    }
}
