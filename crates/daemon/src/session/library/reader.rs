//! Reading the offline library for the web finder and the article views.
//! Port of the reference `offline_reader.py` (search, article and entry).
//!
//! The reader is the tool server named in the `library` settings (openzim-mcp),
//! asked through the shared MCP transport (`search::mcp::invoke`), which runs it
//! in the stdio sandbox with Happy Bot's archive folder shared read-only. The
//! archives in use are `shelf::in_use`; a page is addressed by its archive's
//! book and its path inside that archive (`archive_for`; no book means the
//! first in use).
//!
//! `search` asks for exact titles (`zim_search` mode "title") and full-text
//! matches, either of the one archive in use or of all of them together
//! (`cross_file`, which answers per archive; hits from archives not in use are
//! dropped). Archives whose title starts with what was typed come first as hits
//! for their front page (`zim::main_page`), then exact titles, then full-text
//! hits taken in turn from each archive. Category-like pages and an offer's
//! `skip_titles` are left out. Each hit is `{title, location, snippet, kind:
//! "article", source: "library", archive, shelf}`.
//!
//! `article` gives a page as light Markdown (`article::clean`). It and
//! `entry` (any file of a page, for `pages.rs`) read the archive directly
//! first (`zim::read`), which needs no process and has no MCP reply limit,
//! and fall back to the reader's `zim_get` with `binary` for packing the Rust
//! reader does not unpack (xz), retrying briefly when an older reader is
//! rate-limited. Reader calls block on a child process for about a second
//! and return `ReaderError` with a plain message.
use super::{article, catalog, shelf, zim};
use crate::session::{Session, search::mcp};
use base64::{Engine, engine::general_purpose::STANDARD};
use happy_bot_core::schema::Config;
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::LazyLock, time::Duration};

const SKIPPED_PREFIXES: [&str; 5] = ["Category:", "Template:", "Portal:", "Wikipedia:", "File:"];
const FRONT_PAGE: &str = "The front page of this archive.";
const FRONT_PAGES: usize = 3;
const NAME_CHARS: usize = 3;
/// Full-text matches asked of each archive when several are searched at once.
const PER_ARCHIVE: usize = 12;
const MAX_ENTRY_BYTES: u64 = 25_000_000;
const MAX_ARTICLE_BYTES: u64 = 8 * 1024 * 1024;
const RATE_LIMIT_RETRIES: usize = 3;
/// A reader set up before its limit was raised asks a page's files to wait.
static RATE_LIMITED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Rate limit exceeded.*?wait ([\d.]+) seconds").unwrap());

/// The offline library could not answer; `configured` is false when it is
/// not set up at all.
#[derive(Debug)]
pub(super) struct ReaderError {
    pub message: String,
    pub configured: bool,
}
fn failed(message: impl Into<String>) -> ReaderError {
    ReaderError {
        message: message.into(),
        configured: true,
    }
}
fn not_set_up(message: &str) -> ReaderError {
    ReaderError {
        message: message.into(),
        configured: false,
    }
}
type Read<T> = Result<T, ReaderError>;

/// The archive in use for `book`, or the first in use when none is named.
pub(super) fn archive_for(c: &Config, book: &str) -> Read<shelf::Archive> {
    let used = shelf::in_use(&shelf::settings(c));
    let Some(first) = used.first() else {
        return Err(not_set_up(
            "The offline library is not set up, or its archives are no longer there.",
        ));
    };
    if book.is_empty() {
        return Ok(first.clone());
    }
    used.into_iter()
        .find(|a| a.book == book)
        .ok_or_else(|| failed("That archive is not in use any more."))
}

/// The text content of an MCP tool result.
pub(super) fn text(result: &Value) -> String {
    result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
async fn call(c: &Config, tool: &str, arguments: Value) -> Read<Value> {
    let server = &shelf::settings(c).server;
    let entry = c
        .tool_servers
        .get(server)
        .filter(|_| !server.is_empty())
        .ok_or_else(|| not_set_up("The offline library is not set up."))?;
    let result = mcp::invoke(
        entry,
        c.agent.local_only,
        json!({"name":tool,"arguments":arguments}),
    )
    .await
    .map_err(|e| {
        failed(format!(
            "The offline library did not answer ({})",
            e.message
        ))
    })?;
    let body = text(&result);
    let data = if result["structuredContent"].is_object() {
        result["structuredContent"].clone()
    } else {
        serde_json::from_str::<Value>(&body).map_err(|_| {
            let shown: String = body.chars().take(200).collect();
            failed(format!(
                "The offline library gave an answer Happy Bot cannot read: {shown}"
            ))
        })?
    };
    let error = data["error"].as_str().is_some_and(|e| !e.is_empty()) || data["error"] == true;
    if result["isError"] == true || error {
        let message = [&data["message"], &data["error"]]
            .into_iter()
            .find_map(|v| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
            .unwrap_or_else(|| body.chars().take(200).collect());
        return Err(failed(message));
    }
    Ok(data)
}

struct Shelf {
    title: String,
    skip: Option<&'static Regex>,
}
fn listed(shelf: &Shelf, title: &str) -> bool {
    !SKIPPED_PREFIXES.iter().any(|p| title.starts_with(p))
        && !shelf.skip.is_some_and(|s| s.is_match(title))
}

/// Pages for the typed text from every archive in use, best first.
pub(super) async fn search(c: &Config, text: &str, limit: usize) -> Read<Vec<Value>> {
    let used = shelf::in_use(&shelf::settings(c));
    if used.is_empty() {
        archive_for(c, "")?;
    }
    let shelves: BTreeMap<String, Shelf> = used
        .iter()
        .map(|a| {
            let skip = catalog::matched(&a.book).and_then(|(o, ..)| o.skip_titles());
            (
                a.book.clone(),
                Shelf {
                    title: catalog::title(&a.book),
                    skip,
                },
            )
        })
        .collect();
    let together = used.len() > 1;
    let scope = if together {
        json!({"cross_file":true})
    } else {
        json!({"zim_file_path":used[0].path})
    };
    let with = |mut v: Value| {
        v.as_object_mut()
            .unwrap()
            .extend(scope.as_object().unwrap().clone());
        v
    };
    let exact = call(
        c,
        "zim_search",
        with(json!({"query":text,"mode":"title","limit":(2 * used.len()).max(3)})),
    );
    let full_limit = if together { PER_ARCHIVE } else { limit + 4 };
    let full = call(
        c,
        "zim_search",
        with(json!({"query":text,"limit":full_limit})),
    );
    let (exact, full) = tokio::join!(exact, full);
    let (exact, full) = (exact?, full?);
    let mut hits: Vec<Value> = vec![];
    let mut add = |archive: &shelf::Archive, row: &Value, snippet: String| {
        let (title, path) = (
            row["title"].as_str().unwrap_or(""),
            row["path"].as_str().unwrap_or(""),
        );
        if path.is_empty() || !listed(&shelves[&archive.book], title) {
            return;
        }
        if let Some(known) = hits
            .iter_mut()
            .find(|h| h["archive"] == archive.book && h["location"] == path)
        {
            if known["snippet"] == "" {
                known["snippet"] = snippet.into();
            }
            return;
        }
        hits.push(
            json!({"title":title,"location":path,"snippet":snippet,"kind":"article",
            "source":"library","archive":archive.book,"shelf":shelves[&archive.book].title}),
        );
    };
    let wanted = text.trim().to_lowercase();
    if wanted.chars().count() >= NAME_CHARS {
        let named = used.iter().filter(|a| {
            let title = shelves[&a.book].title.to_lowercase();
            title.starts_with(&wanted) || title.split_whitespace().any(|w| w.starts_with(&wanted))
        });
        for archive in named.take(FRONT_PAGES) {
            let front = zim::main_page(&archive.path).unwrap_or_default();
            add(
                archive,
                &json!({"title":shelves[&archive.book].title,"path":front}),
                FRONT_PAGE.into(),
            );
        }
    }
    for row in exact["results"].as_array().into_iter().flatten() {
        let archive = if together {
            used.iter()
                .find(|a| row["zim_file"].as_str() == a.path.to_str())
        } else {
            used.first()
        };
        if let Some(archive) = archive
            && row["title"].as_str().unwrap_or("").to_lowercase() == wanted
        {
            add(archive, row, String::new());
        }
    }
    let ranked: Vec<Vec<Value>> = if together {
        used.iter()
            .map(|a| {
                full["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|r| {
                        r["result"].is_object() && r["zim_file_path"].as_str() == a.path.to_str()
                    })
                    .and_then(|r| r["result"]["results"].as_array().cloned())
                    .unwrap_or_default()
            })
            .collect()
    } else {
        vec![full["results"].as_array().cloned().unwrap_or_default()]
    };
    let deepest = ranked.iter().map(Vec::len).max().unwrap_or(0);
    for position in 0..deepest {
        for (archive, rows) in used.iter().zip(&ranked) {
            if let Some(row) = rows.get(position) {
                add(
                    archive,
                    row,
                    article::plain(row["snippet"].as_str().unwrap_or("")),
                );
            }
        }
    }
    hits.truncate(limit);
    Ok(hits)
}

/// Read `path` straight from the archive file, on a blocking thread.
async fn direct(archive: PathBuf, path: String, limit: u64) -> Option<zim::Entry> {
    tokio::task::spawn_blocking(move || zim::read(&archive, &path, limit).ok().flatten())
        .await
        .ok()
        .flatten()
}
async fn fetched(c: &Config, archive: &shelf::Archive, path: &str, limit: u64) -> Read<Value> {
    let arguments = json!({"zim_file_path":archive.path,"entry_path":path,"binary":true,"max_content_length":limit});
    let mut attempt = 0;
    loop {
        match call(c, "zim_get", arguments.clone()).await {
            Err(e) if attempt < RATE_LIMIT_RETRIES => {
                let wait = RATE_LIMITED
                    .captures(&e.message)
                    .and_then(|w| w[1].parse::<f64>().ok());
                let Some(wait) = wait else { return Err(e) };
                tokio::time::sleep(Duration::from_secs_f64((wait + 0.05).min(1.0))).await;
                attempt += 1;
            }
            other => return other,
        }
    }
}
fn decoded(data: &Value) -> Read<Vec<u8>> {
    STANDARD
        .decode(data["data"].as_str().unwrap_or(""))
        .map_err(|_| failed("That could not be read."))
}

/// `(bytes, MIME type)` of any entry of `book`'s archive, for the page server.
pub(super) async fn entry(s: &Session, book: &str, path: &str) -> Read<(Vec<u8>, String)> {
    if path.is_empty() || path.len() > 1000 {
        return Err(failed("That is not in the archive."));
    }
    let c = s.settings().value.clone();
    let archive = archive_for(&c, book)?;
    if let Some(found) = direct(archive.path.clone(), path.into(), MAX_ENTRY_BYTES).await {
        return Ok((found.bytes, found.mime));
    }
    let data = fetched(&c, &archive, path, MAX_ENTRY_BYTES).await?;
    if data["truncated"] == true {
        return Err(failed("That is too big to show."));
    }
    let mime = data["mime_type"]
        .as_str()
        .unwrap_or("application/octet-stream")
        .to_owned();
    Ok((decoded(&data)?, mime))
}

/// `{title, path, archive, shelf, text, cut}` for the page at `path` in
/// `book`'s archive, as light Markdown.
pub(super) async fn read_article(c: &Config, book: &str, path: &str) -> Read<Value> {
    let path = super::percent_decode(path);
    if path.is_empty() || path.chars().count() > 500 {
        return Err(failed("That is not an article."));
    }
    let archive = archive_for(c, book)?;
    let (html, mime, title, shown) =
        match direct(archive.path.clone(), path.clone(), MAX_ARTICLE_BYTES).await {
            Some(found) => (found.bytes, found.mime, found.title, path.clone()),
            None => {
                let data = fetched(c, &archive, &path, MAX_ARTICLE_BYTES).await?;
                let bytes = decoded(&data).map_err(|_| failed("The article could not be read."))?;
                let mime = data["mime_type"].as_str().unwrap_or("").to_owned();
                let title = data["title"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned);
                let shown = data["path"]
                    .as_str()
                    .filter(|p| !p.is_empty())
                    .unwrap_or(&path)
                    .to_owned();
                (
                    bytes,
                    mime,
                    title.unwrap_or_else(|| path.replace('_', " ")),
                    shown,
                )
            }
        };
    if !mime.starts_with("text/html") {
        return Err(failed("That page is not an article."));
    }
    let (text, cut) = article::clean(&String::from_utf8_lossy(&html));
    let title = if title == path {
        path.replace('_', " ")
    } else {
        title
    };
    Ok(json!({"title":title,"path":shown,"archive":archive.book,
        "shelf":catalog::title(&archive.book),"text":text,"cut":cut}))
}
