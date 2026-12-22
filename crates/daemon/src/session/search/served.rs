//! Happy Bot's own search servers, answered inside the daemon when a chat
//! calls them (`tools::Connected`), so a chat never starts a copy of this
//! program to search. The tool, its limits and its result text come from
//! `happy_bot_core::search::served`, which `happy-bot file-index-serve` and
//! `web-search-serve` also answer with, so the model reads the same thing
//! either way. Failures are the reference servers' sentences
//! (`file_index_server.py`, `web_search_server.py`), returned as the call's
//! error. [`web_card`] is the sources card the reference attaches to the web
//! search role's results (`mcp_bridge.web_card`).
use super::{LIMIT, READS, TIMEOUT, bounded, index, links};
use crate::session::{
    Session,
    api::{Fault, Result},
    network,
};
use happy_bot_core::{
    schema::ToolServer,
    search::{
        Backend,
        served::{self, Kind},
    },
};
use happy_bot_platform::files;
use serde_json::Value;
use std::time::Duration;

const MAX_QUERY_CHARS: usize = 400;
const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;

/// The text of one call to `server`'s `kind` tool with `arguments`.
pub(in crate::session) async fn run(
    _session: &Session,
    server: &ToolServer,
    kind: Kind,
    arguments: &Value,
) -> Result<String> {
    let query = arguments["query"].as_str().unwrap_or_default();
    let limit = kind.limit(arguments);
    let option = server.args.get(2).map(String::as_str).unwrap_or_default();
    let rows = match kind {
        Kind::Files => {
            let backend = match option {
                "kde" => Backend::Baloo,
                "locate" => Backend::Plocate,
                "folders" => Backend::Folders,
                _ => return Err(Fault::invalid("Choose kde, locate or folders.")),
            };
            find(backend, query, limit).await?
        }
        Kind::Web => web(option, query, limit).await?,
    };
    Ok(served::results_text(kind, &rows))
}

async fn find(backend: Backend, query: &str, limit: usize) -> Result<Vec<Value>> {
    let text = query.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Ok(vec![]);
    }
    let candidates = if backend == Backend::Folders {
        bounded(&READS, LIMIT, move || files::folders(&text, limit))
            .await
            .map_err(|_| Fault::from(TIMEOUT))?
    } else {
        index(backend, text, limit).await?
    };
    let hits = bounded(&READS, LIMIT, move || files::hits(candidates, limit))
        .await
        .map_err(|_| Fault::from(TIMEOUT))?;
    Ok(hits
        .iter()
        .map(|hit| served::file_row(&hit.location))
        .collect())
}

async fn web(base: &str, query: &str, limit: usize) -> Result<Vec<Value>> {
    let text = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_QUERY_CHARS)
        .collect::<String>();
    if text.is_empty() {
        return Ok(vec![]);
    }
    let unreachable = || {
        Fault::failed(format!(
            "SearXNG could not be reached at {base}. Check that it is running."
        ))
    };
    crate::session::managed::ensure(crate::session::managed::WEB, base).await?;
    let mut url = network::endpoint(&format!("{}/search", base.trim_end_matches('/')))?;
    url.query_pairs_mut()
        .append_pair("q", &text)
        .append_pair("format", "json");
    let response = network::client(&url, Duration::from_secs(20))?
        .get(url)
        .send()
        .await
        .map_err(|_| unreachable())?;
    let status = response.status();
    if status.as_u16() == 403 {
        return Err(Fault::failed(
            "This SearXNG refuses JSON results. Add json to search: formats: in its settings.yml, then restart it.",
        ));
    }
    if !status.is_success() {
        return Err(Fault::failed(format!(
            "SearXNG answered with an error ({}). Check that it is running.",
            status.as_u16()
        )));
    }
    let body = network::read(response, MAX_REPLY_BYTES + 1)
        .await
        .map_err(|_| unreachable())?;
    if body.len() > MAX_REPLY_BYTES {
        return Err(Fault::failed("SearXNG sent a reply that is too large."));
    }
    let data: Value = serde_json::from_slice(&body)
        .map_err(|_| Fault::failed("SearXNG did not send search results. Check its address."))?;
    let mut rows = vec![];
    for item in data["results"].as_array().into_iter().flatten() {
        let Some(link) = item["url"].as_str() else {
            continue;
        };
        if link.starts_with("http://") || link.starts_with("https://") {
            rows.push(served::web_row(
                item["title"].as_str().unwrap_or_default(),
                link,
                item["content"].as_str().unwrap_or_default(),
            ));
        }
        if rows.len() >= limit {
            break;
        }
    }
    Ok(rows)
}

/// `{"kind": "web_sources", "links": [...]}` for up to six links in a web
/// search tool's result, or `None` when it has none.
pub(in crate::session) fn web_card(text: &str) -> Option<Value> {
    let data = serde_json::from_str::<Value>(text).ok()?;
    let mut hits = vec![];
    links(&data, &mut hits, 6, 0);
    let links = hits
        .iter()
        .map(|h| serde_json::json!({"title":h["title"],"url":h["url"]}))
        .collect::<Vec<_>>();
    (!links.is_empty()).then(|| serde_json::json!({"kind":"web_sources","links":links}))
}
