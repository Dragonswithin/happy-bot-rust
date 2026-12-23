//! The file role is the only tool callable from the input field. All paths,
//! including built-in index hits, pass through the same private-store checks.
pub(super) mod discovery;
mod http;
pub(super) mod mcp;
#[cfg(target_os = "linux")]
pub(super) mod searxng;
pub(super) mod served;
pub(super) mod setup;
#[cfg(any(target_os = "linux", feature = "commands"))]
mod stdio;
#[cfg(windows)]
pub(super) use super::absent::searxng;
#[cfg(all(windows, not(feature = "commands")))]
use super::absent::stdio;
use super::{Session, bounded, redaction::secrets};
use happy_bot_core::{
    schema::{Config, FactInput},
    search::{self, Backend, Candidate, Hit, Outcome, Problem, Source},
};
use happy_bot_platform::files;
use serde_json::{Value, json};
use std::{process::Stdio, sync::Arc, time::Duration};
#[cfg(target_os = "linux")]
pub(super) use stdio::environment;
use tokio::{io::AsyncReadExt, process::Command, sync::Semaphore, time::timeout};

pub(super) const PROTOCOL: &str = "2025-06-18";
/// One MCP reply, as the reference `mcp_client.MAX_RESPONSE_BYTES`: a
/// full-text search across many offline archives easily exceeds 1 MiB.
pub(super) const MAX_REPLY: usize = 16 * 1024 * 1024;
const TIMEOUT: Problem = Problem::new("timeout", "The file index took too long to respond.");
const LIMIT: Duration = Duration::from_secs(5);
static SEARCHES: Semaphore = Semaphore::const_new(4);
static READS: Semaphore = Semaphore::const_new(4);

fn initialize() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":PROTOCOL,"capabilities":{},"clientInfo":{"name":"happy-bot","version":env!("CARGO_PKG_VERSION")}
    }})
}
fn initialized() -> Value {
    json!({"jsonrpc":"2.0","method":"notifications/initialized"})
}
fn request(params: Value) -> Value {
    if params.is_null() {
        return json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}});
    }
    json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":params})
}
fn result(mut message: Value, id: u32) -> Outcome<Value> {
    if message["jsonrpc"] != "2.0"
        || message["id"] != id
        || message.get("error").is_some()
        || !message["result"].is_object()
    {
        return Err(Problem::failed(
            "The file index did not return a valid MCP result.",
        ));
    }
    Ok(message["result"].take())
}

/// Ask a file index of this computer.
async fn index(backend: Backend, text: String, limit: usize) -> Outcome<Vec<Candidate>> {
    if backend.in_process() {
        return bounded(&READS, LIMIT, move || files::read(backend, &text, limit))
            .await
            .map_err(|_| TIMEOUT)?;
    }
    let failed = Problem::failed(
        "The selected file index is unavailable. Check the program and its database.",
    );
    let prepare = text.clone();
    let command = bounded(&READS, LIMIT, move || {
        files::index_command(backend, &prepare, limit)
    })
    .await
    .map_err(|_| TIMEOUT)??;
    let mut child = Command::from(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| failed)?;
    let mut out = child
        .stdout
        .take()
        .ok_or(failed)?
        .take(MAX_REPLY as u64 + 1);
    let mut err = child.stderr.take().ok_or(failed)?.take(8193);
    let mut bytes = Vec::new();
    let mut diagnostics = Vec::new();
    tokio::try_join!(
        out.read_to_end(&mut bytes),
        err.read_to_end(&mut diagnostics)
    )
    .map_err(|_| failed)?;
    if bytes.len() > MAX_REPLY || diagnostics.len() > 8192 {
        return Err(Problem::failed("The file index returned too much data."));
    }
    let status = child.wait().await.map_err(|_| failed)?;
    if !status.success()
        && !(backend == Backend::Plocate
            && status.code() == Some(1)
            && bytes.is_empty()
            && diagnostics.is_empty())
    {
        return Err(failed);
    }
    Ok(files::indexed_paths(backend, &bytes, &text))
}

fn contains(text: &str, secret: &str) -> bool {
    if secret.is_empty() {
        return false;
    }
    if secret.len() >= 4 || secret.chars().any(|c| !c.is_alphanumeric() && c != '_') {
        return text.contains(secret);
    }
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|v| v == secret)
}
fn contains_header(text: &str, header: &str) -> bool {
    contains(text, header)
        || header.split_once(' ').is_some_and(|(scheme, value)| {
            (scheme.eq_ignore_ascii_case("bearer") || scheme.eq_ignore_ascii_case("basic"))
                && contains(text, value.trim())
        })
}

/// Whether `text` holds a credential Happy Bot knows or, with `include_facts`,
/// a remembered fact kept on this computer. Callers refuse or withhold it.
pub(super) fn private(text: &str, config: &Config, token: &str, include_facts: bool) -> bool {
    let credentials = [
        token,
        &config.voice.api_key,
        &config.pictures.api_key,
        &config.photos.api_key,
        &config.pim.dav.password,
        &config.pim.mail.password,
        &config.home.token,
    ];
    credentials.into_iter().any(|secret| contains(text, secret))
        || config.models.values().any(|model| {
            contains(text, &model.api_key)
                || secrets(&model.headers).any(|secret| contains_header(text, secret))
        })
        || config.tool_servers.values().any(|server| {
            secrets(&server.headers).any(|secret| contains_header(text, secret))
                || secrets(&server.env).any(|secret| contains(text, secret))
        })
        || include_facts
            && config.agent.remembered_facts.iter().flatten().any(
                |fact| matches!(fact,FactInput::Fact(f) if f.local_only && contains(text,&f.text)),
            )
}

// Check the original strings before JSON escaping can split a credential.
// Search profiles can also contain nested, user-supplied fixed arguments.
pub(super) fn private_arguments(value: &Value, sensitive: &impl Fn(&str) -> bool) -> bool {
    match value {
        Value::String(text) => sensitive(text),
        Value::Array(items) => items.iter().any(|v| private_arguments(v, sensitive)),
        Value::Object(map) => map
            .iter()
            .any(|(k, v)| sensitive(k) || private_arguments(v, sensitive)),
        _ => false,
    }
}

async fn find(session: &Session, config: &Config, text: String, limit: usize) -> Outcome<Vec<Hit>> {
    let source = Source::files(config)?;
    let limit = source.limit(limit);
    let candidates = match source.backend {
        Backend::Baloo | Backend::Plocate | Backend::Windows | Backend::Folders => {
            index(source.backend, text, limit).await?
        }
        Backend::Searxng => return Err(Problem::invalid("Choose a file index.")),
        Backend::Http | Backend::Stdio => {
            let params = source.arguments(&text);
            if private_arguments(&params["arguments"], &|value| {
                private(value, config, &session.token, !source.local_only)
            }) {
                return Err(Problem::new(
                    "private",
                    "That search contains private Happy Bot data.",
                ));
            }
            let reply = if source.backend == Backend::Stdio {
                stdio::call(&source, params).await?
            } else {
                let server = source.server.clone();
                let offline = source.local_only;
                bounded(&READS, LIMIT, move || http::call(&server, offline, params))
                    .await
                    .map_err(|_| TIMEOUT)??
            };
            let mut found = search::extract(&reply)?;
            found.retain(|c| {
                ![c.path.to_string_lossy().as_ref(), &c.title, &c.snippet]
                    .into_iter()
                    .any(|text| private(text, config, &session.token, false))
            });
            found
        }
    };
    bounded(&READS, LIMIT, move || files::hits(candidates, limit))
        .await
        .map_err(|_| TIMEOUT)
}

pub(super) async fn files(session: Arc<Session>, text: String, limit: usize) -> Outcome<Vec<Hit>> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.chars().any(char::is_control) {
        return Err(Problem::invalid("Use one line of search text."));
    }
    let _slot = SEARCHES
        .try_acquire()
        .map_err(|_| Problem::new("busy", "The file index is busy. Try again."))?;
    timeout(
        LIMIT,
        find(&session, &session.settings().value, text, limit),
    )
    .await
    .map_err(|_| TIMEOUT)?
}

/// Web requests are explicit (assistant or a search button). The instant
/// search path above never routes to these providers.
pub(super) async fn web(
    session: &Session,
    query: &str,
    limit: usize,
) -> super::api::Result<Vec<Value>> {
    web_from(session, &session.settings().value, query, limit).await
}
async fn web_from(
    session: &Session,
    config: &Config,
    query: &str,
    limit: usize,
) -> super::api::Result<Vec<Value>> {
    use super::{api::Fault, network};
    let source = Source::web(config)?;
    let text = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(400)
        .collect::<String>();
    if text.is_empty() {
        return Ok(vec![]);
    }
    let params = source.arguments(&text);
    if private_arguments(&params["arguments"], &|s| {
        private(s, config, &session.token, true)
    }) {
        return Err(Fault::denied(
            "That search contains private Happy Bot data.",
        ));
    }
    let limit = source.limit(limit.clamp(1, 20));
    let bad = || Fault::failed("The web tool did not return search results.");
    let reply = match source.backend {
        Backend::Searxng => {
            super::managed::ensure(super::managed::WEB, &source.server.args[2]).await?;
            let mut url = network::endpoint(&format!(
                "{}/search",
                source.server.args[2].trim_end_matches('/')
            ))?;
            url.query_pairs_mut()
                .append_pair("q", &text)
                .append_pair("format", "json");
            let response = network::client(&url, Duration::from_secs(20))?
                .get(url)
                .send()
                .await
                .map_err(network::unreachable)?;
            let payload = network::read(response, 4 * 1024 * 1024).await?;
            serde_json::from_slice(&payload).map_err(|_| bad())?
        }
        Backend::Stdio => timeout(Duration::from_secs(30), stdio::call(&source, params))
            .await
            .map_err(|_| TIMEOUT)??,
        Backend::Http => {
            let server = source.server.clone();
            bounded(&READS, Duration::from_secs(30), move || {
                http::call(&server, false, params)
            })
            .await
            .map_err(|_| TIMEOUT)??
        }
        _ => return Err(bad()),
    };
    if reply["isError"] == true {
        return Err(bad());
    }
    let mut hits = vec![];
    links(&reply, &mut hits, limit, 0);
    hits.retain(|v| !private_arguments(v, &|t| private(t, config, &session.token, false)));
    Ok(hits)
}
fn links(data: &Value, hits: &mut Vec<Value>, limit: usize, depth: usize) {
    if depth > 8 || hits.len() >= limit {
        return;
    }
    match data {
        Value::Array(list) => {
            for v in list {
                links(v, hits, limit, depth + 1);
                if hits.len() >= limit {
                    break;
                }
            }
        }
        Value::Object(map) => {
            let get = |keys: &[&str]| {
                keys.iter()
                    .find_map(|k| map.get(*k)?.as_str())
                    .unwrap_or_default()
            };
            let link = get(&["url", "href", "link", "uri"]);
            if link.len() <= 4096 && happy_bot_core::site_identity(link).is_some() {
                if !hits.iter().any(|v| v["url"] == link) {
                    let title = get(&["title", "name", "label"]).trim();
                    hits.push(json!({"kind":"link","url":link,"title":if title.is_empty(){link}else{title}.chars().take(320).collect::<String>(),"snippet":get(&["snippet","description","content","text"]).chars().take(1200).collect::<String>()}));
                }
            } else {
                for key in [
                    "structuredContent",
                    "results",
                    "items",
                    "content",
                    "text",
                    "data",
                    "hits",
                ] {
                    if let Some(child) = map.get(key) {
                        links(child, hits, limit, depth + 1);
                    }
                }
            }
        }
        Value::String(text) => {
            if let Ok(v @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str(text) {
                links(&v, hits, limit, depth + 1);
            } else {
                for word in text.split_whitespace() {
                    let url = word
                        .rsplit("](")
                        .next()
                        .unwrap_or(word)
                        .trim_matches(['<', '>', '(', ')', ',', '.']);
                    if url.starts_with("https://") || url.starts_with("http://") {
                        links(&json!({"url":url}), hits, limit, depth + 1);
                    }
                    if hits.len() >= limit {
                        break;
                    }
                }
            }
        }
        _ => {}
    }
}
