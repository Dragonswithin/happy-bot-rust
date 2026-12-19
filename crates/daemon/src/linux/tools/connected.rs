//! Keep model-visible names separate from the server and original tool names.
//! A settings change invalidates the binding before a pending call can run.
use super::{Fault, Result, Value, json, validate};
use crate::linux::{
    Session,
    search::{self, mcp},
};
use happy_bot_core::{Settings, loopback, schema::Config};
use std::{collections::BTreeMap, path::Path, sync::Arc};

#[derive(Default)]
pub(in crate::linux) struct Connected {
    snapshot: Option<Arc<Settings>>,
    tools: BTreeMap<String, (String, String)>,
    specs: Vec<Value>,
    apps: Vec<String>,
    listed: BTreeMap<(String, String), Value>,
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
pub(in crate::linux) fn alias(server: &str, tool: &str) -> String {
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
fn schema(tool: &Value) -> Value {
    if tool["inputSchema"].is_object() {
        tool["inputSchema"].clone()
    } else {
        json!({"type":"object","properties":{}})
    }
}
fn unavailable() -> Fault {
    Fault::denied("The connected tool or its settings have changed. Please try again.")
}
fn text(result: Value) -> Result<String> {
    if result["isError"] == true {
        return Err(Fault::failed(
            "The connected application reported an error.",
        ));
    }
    let body = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let text = if !body.is_empty() {
        body
    } else if !result["structuredContent"].is_null() {
        result["structuredContent"].to_string()
    } else {
        "The tool returned no text.".to_string()
    };
    Ok(text.chars().take(32768).collect())
}
impl Connected {
    pub async fn load(s: &Session, dry: bool) -> Self {
        let snapshot = s.settings();
        let c = &snapshot.value;
        let mut out = Self {
            snapshot: Some(snapshot.clone()),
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
            {
                // Built-in roles are served directly. Never recursively call
                // this session's own exported tool catalog.
                continue;
            }
            if entry.on_demand {
                out.apps.push(server.clone());
                continue;
            }
            jobs.push(async move { (server, mcp::list(entry, c.agent.local_only).await) });
        }
        let mut jobs = jobs.into_iter();
        while jobs.len() > 0 {
            for (server, response) in futures_util::future::join_all(jobs.by_ref().take(4)).await {
                let Ok(tools) = response else {
                    out.warnings
                        .push(format!("Could not list tools from {server}."));
                    continue;
                };
                for tool in tools {
                    let name = tool["name"].as_str().unwrap_or_default();
                    if !allowed(c, server, name)
                        || search::private(&tool.to_string(), c, &s.token, false)
                    {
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
                    let description = tool["description"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(1200)
                        .collect::<String>();
                    out.specs.push(json!({"name":model_name,"description":description,"parameters":schema(&tool)}));
                    out.tools
                        .insert(model_name, (server.clone(), name.to_string()));
                }
            }
        }
        if !out.apps.is_empty() {
            let summary = out
                .apps
                .iter()
                .map(|server| {
                    format!(
                        "{server}: {}",
                        c.tool_servers[server]
                            .description
                            .chars()
                            .take(200)
                            .collect::<String>()
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            for name in ["list_app_tools", "use_app_tool"] {
                let mut params = super::CATALOG[name]["parameters"].clone();
                params["properties"]["app"]["enum"] = json!(out.apps);
                params["properties"]["app"]["description"] = json!("Connected app id");
                let description = if name == "list_app_tools" {
                    format!(
                        "Discover connected operations. Omit app to list connections. Available apps: {summary}"
                    )
                } else {
                    "Run a connected tool previously discovered with list_app_tools.".into()
                };
                out.specs
                    .push(json!({"name":name,"description":description,"parameters":params}));
            }
        }
        out
    }
    pub fn extend(&self, specs: &mut Vec<Value>) {
        specs.extend(self.specs.iter().cloned());
    }
    fn binding<'a>(&'a self, name: &str, args: &'a Value) -> Option<(&'a str, &'a str)> {
        if name == "use_app_tool" {
            return Some((args["app"].as_str()?, args["tool"].as_str()?));
        }
        self.tools
            .get(name)
            .map(|(server, tool)| (server.as_str(), tool.as_str()))
    }
    pub fn risk(&self, name: &str, args: &Value) -> Option<(&'static str, bool)> {
        let (server, _) = self.binding(name, args)?;
        let entry = &self.snapshot.as_ref()?.value.tool_servers.get(server)?;
        Some(if entry.read_only {
            ("read", entry.approve_each_call)
        } else if entry.approve_each_call || dangerous(args) {
            ("danger", true)
        } else {
            ("change", false)
        })
    }
    pub async fn run(&mut self, s: &Session, name: &str, args: &Value) -> Result<String> {
        let snapshot = self
            .snapshot
            .as_ref()
            .filter(|v| Arc::ptr_eq(v, &s.settings()))
            .ok_or_else(unavailable)?;
        let c = &snapshot.value;
        if name == "list_app_tools" {
            let app = args["app"].as_str().unwrap_or_default();
            let filter = args["search"].as_str().unwrap_or_default().to_lowercase();
            let matches =
                |v: &Value| filter.is_empty() || v.to_string().to_lowercase().contains(&filter);
            if app.is_empty() {
                let apps = self
                    .apps
                    .iter()
                    .map(|n| json!({"app":n,"description":c.tool_servers[n].description}))
                    .filter(matches)
                    .collect::<Vec<_>>();
                return Ok(json!(apps).to_string());
            }
            if !self.apps.iter().any(|n| n == app) {
                return Err(unavailable());
            }
            let mut results = vec![];
            for tool in mcp::list(&c.tool_servers[app], c.agent.local_only).await? {
                let Some(raw) = tool["name"].as_str() else {
                    continue;
                };
                if allowed(c, app, raw)
                    && matches(&tool)
                    && !search::private(&tool.to_string(), c, &s.token, false)
                {
                    self.listed
                        .insert((app.to_string(), raw.to_string()), schema(&tool));
                    results.push(tool);
                }
            }
            return Ok(json!(results).to_string());
        }
        let (server, tool) = self.binding(name, args).ok_or_else(unavailable)?;
        if !allowed(c, server, tool) {
            return Err(unavailable());
        }
        let mut inner = args.clone();
        if name == "use_app_tool" {
            let schema = self
                .listed
                .get(&(server.to_string(), tool.to_string()))
                .ok_or_else(|| Fault::invalid("List the app's tools first."))?;
            inner = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
            validate(&inner, schema)?;
        }
        let entry = &c.tool_servers[server];
        let params = json!({"name":tool,"arguments":inner});
        if search::private_arguments(&params, &|v| {
            search::private(v, c, &s.token, !c.agent.local_only)
        }) {
            return Err(Fault::denied("Remove private data before using this tool."));
        }
        text(mcp::invoke(entry, c.agent.local_only, params).await?)
    }
}
