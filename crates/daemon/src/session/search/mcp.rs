//! Shared MCP listing and invocation for search setup, the chat dispatcher
//! and the offline library reader (`library/reader.rs`). A server that is an
//! installed application's own command line goes to `app_servers`, which keeps
//! its session; every other stdio server runs once per call in `stdio`.
use super::{Backend, Source, http, stdio};
use crate::session::{
    Session,
    api::{Fault, Result},
    app_servers, network,
};
use happy_bot_core::{
    loopback,
    schema::{Role, ToolServer},
    search::served,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path, time::Duration};
use tokio::{sync::Semaphore, time::timeout};
static CALLS: Semaphore = Semaphore::const_new(6);

/// Which of Happy Bot's own search servers `server` runs, if any; the daemon
/// answers those itself (`search::served`).
pub(in crate::session) fn internal(server: &ToolServer) -> Option<served::Kind> {
    if !server.url.is_empty() || Path::new(&server.command).file_name()? != "happy-bot" {
        return None;
    }
    served::Kind::of(server.args.first()?)
}
pub(in crate::session) async fn invoke(
    server: &ToolServer,
    local_only: bool,
    params: Value,
) -> Result {
    invoke_within(server, local_only, params, Duration::from_secs(45)).await
}
/// `invoke` with a different limit for a stdio server's whole session, for a
/// first start that may have to fetch the server's package (the offline
/// library reader through `uvx`).
pub(in crate::session) async fn invoke_within(
    server: &ToolServer,
    local_only: bool,
    params: Value,
    limit: Duration,
) -> Result {
    let _permit = CALLS
        .try_acquire()
        .map_err(|_| Fault::failed("Too many running tools. Try again."))?;
    if !server.enabled {
        return Err(Fault::denied("That tool server is disabled."));
    }
    if !params.is_null()
        && server
            .tools
            .as_ref()
            .is_some_and(|names| !names.iter().any(|n| params["name"] == *n))
    {
        return Err(Fault::denied("This tool is disabled."));
    }
    if !server.url.is_empty() {
        network::endpoint(&server.url)?;
        if local_only && !loopback(&server.url) {
            return Err(Fault::denied("Local Only blocks this server."));
        }
        let server = server.clone();
        return tokio::task::spawn_blocking(move || http::call(&server, local_only, params))
            .await
            .map_err(|_| Fault::failed("The tool server disconnected."))?
            .map_err(Into::into);
    }
    if internal(server).is_some() {
        return Err(Fault::invalid(
            "Use the search role for this built-in server.",
        ));
    }
    if let Some(app) = app_servers::of(server).await {
        return if params.is_null() {
            app_servers::list(server, &app, local_only).await
        } else {
            app_servers::call(server, &app, local_only, params, limit).await
        };
    }
    let role = Role::default();
    let source = Source {
        server,
        role: &role,
        local_only,
        backend: Backend::Stdio,
    };
    timeout(limit, stdio::call(&source, params))
        .await
        .map_err(|_| Fault::failed("Tool server timed out."))?
        .map_err(Into::into)
}
/// Every tool the server offers, as the reference's `list_tools`: the
/// server's `tools` allowlist is applied where tools are offered to a model
/// (`tools::Connected`), not here, so settings can show the rest.
pub(in crate::session) async fn list(server: &ToolServer, offline: bool) -> Result<Vec<Value>> {
    if !server.enabled {
        return Err(Fault::denied("This server is disabled."));
    }
    let tools = if let Some(kind) = internal(server) {
        vec![kind.tool()]
    } else {
        let mut reply = invoke(server, offline, Value::Null).await?;
        reply["tools"]
            .as_array_mut()
            .map(std::mem::take)
            .ok_or_else(|| Fault::failed("No tool list received."))?
    };
    let mut seen = BTreeSet::new();
    Ok(tools
        .into_iter()
        .filter(|t| {
            t["name"].as_str().is_some_and(|n| {
                !n.is_empty()
                    && n.len() <= 128
                    && !n.chars().any(char::is_control)
                    && seen.insert(n.to_string())
            })
        })
        .take(256)
        .collect())
}

pub(super) fn role_for(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    let words = lower
        .split(|c: char| !c.is_ascii_alphabetic())
        .collect::<BTreeSet<_>>();
    let count = |which: &[&str]| which.iter().filter(|w| words.contains(**w)).count();
    let files = count(&[
        "file",
        "files",
        "document",
        "documents",
        "disk",
        "filesystem",
        "folder",
        "folders",
        "localcontext",
        "index",
    ]);
    let web = count(&[
        "web",
        "internet",
        "online",
        "searx",
        "searxng",
        "google",
        "bing",
        "duckduckgo",
        "brave",
        "news",
        "tavily",
    ]);
    match files.cmp(&web) {
        std::cmp::Ordering::Greater => Some("file_search"),
        std::cmp::Ordering::Less => Some("web_search"),
        _ => None,
    }
}
pub(super) fn describe(server: &str, tool: &Value) -> (Value, Option<Value>) {
    let name = tool["name"].as_str().unwrap_or_default();
    let description = tool["description"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(300)
        .collect::<String>();
    let schema = &tool["inputSchema"];
    let props = &schema["properties"];
    let required = schema["required"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let args=props.as_object().into_iter().flatten().map(|(key,v)|json!({"name":key,"type":v["type"].as_str().unwrap_or_default(),"required":required.iter().any(|n|n==key)})).collect::<Vec<_>>();
    let strings = required
        .iter()
        .filter_map(Value::as_str)
        .filter(|&s| props[s]["type"] == "string")
        .collect::<Vec<_>>();
    let query = ["query", "q", "search", "text", "keywords", "term", "prompt"]
        .into_iter()
        .find(|&k| props[k]["type"] == "string")
        .unwrap_or_else(|| if strings.len() == 1 { strings[0] } else { "" });
    let limit = [
        "limit",
        "max_results",
        "top_k",
        "k",
        "count",
        "num_results",
        "n",
    ]
    .into_iter()
    .find(|&k| matches!(props[k]["type"].as_str(), Some("integer" | "number")))
    .unwrap_or("");
    let summary = json!({"name":name,"description":description,"arguments":args,"query_argument":query,"limit_argument":limit});
    let words = format!("{name} {description}").to_ascii_lowercase();
    if query.is_empty()
        || required.iter().any(|v| v != query)
        || !(words.contains("search") || words.contains("find"))
    {
        return (summary, None);
    }
    let role = if name.starts_with("machine_context_") {
        Some("file_search")
    } else {
        role_for(&words)
    };
    let mut fixed = json!({});
    if !limit.is_empty() {
        fixed[limit] = 8.into();
    }
    (summary,role.map(|job|json!({"role":job,"config":{"server":server,"tool":name,"query_argument":query,"arguments":fixed}})))
}
pub(in crate::session) async fn servers(s: &Session, only: &str) -> Result {
    use futures_util::future::join_all;
    let settings = s.settings();
    let c = &settings.value;
    let mut tasks = vec![];
    let mut rows = vec![];
    for (name, entry) in &c.tool_servers {
        if !only.is_empty() && name != only {
            continue;
        }
        tasks.push(async move{
        let mut error=String::new();
        let mut tools=vec![];
        let mut proposals=vec![];
        if entry.enabled {
            match list(entry,c.agent.local_only).await{
                Ok(available)=>for tool in available {
                    let (info,proposal)=describe(name,&tool);
                    if super::private(&info.to_string(),c,&s.token,false){continue;}
                    tools.push(info);
                    proposals.extend(proposal);
                }
                Err(e)=>error=e.message
            }
        }
        json!({"name":name,"enabled":entry.enabled,"read_only":entry.read_only,"tools":tools,"proposals":proposals,"error":error})
    });
        if tasks.len() == 4 {
            rows.extend(join_all(std::mem::take(&mut tasks)).await);
        }
    }
    rows.extend(join_all(tasks).await);
    Ok(json!({"ok":true,"servers":rows}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_propose_a_complete_search() {
        let mut t = json!({"name":"find_documents","inputSchema":{"properties":{"term":{"type":"string"},"top_k":{"type":"number"}},"required":["term"]}});
        let (info, proposal) = describe("local", &t);
        assert_eq!(info["query_argument"], "term");
        assert_eq!(proposal.unwrap()["config"]["arguments"]["top_k"], 8);
        t["inputSchema"]["required"] = json!(["term", "directory"]);
        assert!(describe("local", &t).1.is_none());
        assert!(role_for("search web or files").is_none());
    }
}
