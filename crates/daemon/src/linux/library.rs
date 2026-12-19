//! The offline library: Kiwix ZIM archives read offline in the web finder, in
//! Happy Bot's article views and by the AI. Port of the reference
//! `offline_routes.py` and the daemon wiring around it.
//!
//! Routes, in the reference wire shapes:
//! - `GET /library`: whether it is set up, the archives in use, updating and
//!   the download queue's progress (`setup::status`);
//! - `POST /library/choices` (`{language}`): archives found here and what can
//!   be downloaded (`setup::choices`; reads Kiwix's listings);
//! - `POST /library/use` (`{choice, auto_update}` or `{books, auto_update}`),
//!   `/library/remove` (`{book}`) and `/library/off`;
//! - `POST /library/auto-update` (`{enabled, download}`),
//!   `/library/update-now` (`{download}`) and `/library/cancel`;
//! - `POST /library/reload`: accepted for compatibility; the Rust reader starts
//!   per call, so a replaced archive is read on the next request anyway;
//! - `GET /library/search?q=`, `/library/page?archive=&path=` (an address on
//!   the page server, `pages.rs`) and `/library/article?archive=&path=`
//!   (light Markdown, `reader.rs`).
//!
//! Setup failures are `{ok:false, error, code:"invalid"}` (400); reader
//! failures are `not_configured` (409) when the library is not set up and
//! `tool_failed` (502) when the reader did not answer.
//!
//! `start` brings the monthly timer in step when the daemon starts, and
//! `saved` after a settings save (`preferences::route`) changed the library.
//! `scheduled_main` is `happy-bot-daemon library-update`, which the CLI's
//! `happy-bot library update` (run by that timer) executes without needing a
//! running daemon. The background queue is the session's `library` job.
mod article;
mod catalog;
mod choices;
mod fetch;
#[cfg(test)]
mod fixture;
mod html;
mod kiwix;
mod pages;
mod queue;
mod reader;
mod schedule;
mod setup;
mod shelf;
mod updates;
mod zim;

use super::{
    Session,
    api::{self, Fault, Input, Result},
    platform, preferences, process, sounds,
};
use happy_bot_core::schema::Config;
use serde_json::{Value, json};
use std::sync::Arc;

const MAX_QUERY_CHARS: usize = 300;

/// The tool server that reads the archives, or "" when none is set up.
fn configured(c: &Config) -> String {
    shelf::settings(c).server
}
/// `%XX` sequences decoded once, as the archive names entries as written.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(value) = text
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(value);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn reader_fault(e: reader::ReaderError) -> Fault {
    Fault::new(
        if e.configured {
            "tool_failed"
        } else {
            "not_configured"
        },
        e.message,
    )
}
fn text<'a>(r: &'a Input, key: &str) -> &'a str {
    r.body[key]
        .as_str()
        .or_else(|| r.query.get(key).map(String::as_str))
        .unwrap_or_default()
}

/// `(title, file)` of each archive in use, newest build, in the settings'
/// order: what the chat's system message names (`context::instructions`).
pub(super) fn prompt_archives(library: &happy_bot_core::schema::Library) -> Vec<(String, String)> {
    shelf::in_use(library)
        .into_iter()
        .map(|a| (catalog::title(&a.book), a.path.display().to_string()))
        .collect()
}

/// The `/library` routes (see the module docs).
pub(super) async fn route(s: Arc<Session>, r: &Input) -> Result {
    let settled = |result: std::result::Result<Value, String>| result.map_err(Fault::invalid);
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/library") => api::blocking(move || Ok(setup::status(&s))).await,
        ("POST", "/library/choices") => Ok(choices::choices(&s, text(r, "language")).await),
        ("POST", "/library/use") => settled(
            setup::use_choice(
                &s,
                text(r, "choice"),
                r.body["auto_update"] == true,
                r.body["books"].as_array(),
            )
            .await,
        ),
        ("POST", "/library/remove") => settled(setup::remove(&s, text(r, "book")).await),
        ("POST", "/library/off") => settled(setup::turn_off(&s).await),
        ("POST", "/library/auto-update") => settled(
            updates::set_auto(&s, r.body["enabled"] == true, r.body["download"] == true).await,
        ),
        ("POST", "/library/update-now") => {
            settled(updates::manual(&s, r.body["download"] == true).await)
        }
        ("POST", "/library/cancel") => {
            queue::cancel(&s);
            Ok(api::ok())
        }
        ("POST", "/library/reload") => Ok(api::ok()),
        ("GET", "/library/search") => {
            let query: String = text(r, "q").trim().chars().take(MAX_QUERY_CHARS).collect();
            if query.is_empty() {
                return Ok(json!({"ok":true,"query":"","hits":[]}));
            }
            let c = s.settings().value.clone();
            let hits = reader::search(&c, &query, 8).await.map_err(reader_fault)?;
            Ok(json!({"ok":true,"query":query,"hits":hits}))
        }
        ("GET", "/library/page") => {
            let path = text(r, "path").trim();
            if path.is_empty() {
                return Err(Fault::invalid("path is required"));
            }
            let c = s.settings().value.clone();
            let archive =
                reader::archive_for(&c, text(r, "archive").trim()).map_err(reader_fault)?;
            if configured(&c).is_empty() {
                return Err(Fault::new(
                    "not_configured",
                    "The offline library is not set up.",
                ));
            }
            let url = pages::url(&s, &archive.book, path)
                .await
                .map_err(Fault::failed)?;
            Ok(
                json!({"ok":true,"url":url,"archive":archive.book,"shelf":catalog::title(&archive.book)}),
            )
        }
        ("GET", "/library/article") => {
            let c = s.settings().value.clone();
            let mut found = reader::read_article(&c, text(r, "archive").trim(), text(r, "path"))
                .await
                .map_err(reader_fault)?;
            found["ok"] = true.into();
            Ok(found)
        }
        _ => Err(Fault::new("unknown", "unknown endpoint")),
    }
}

/// After a settings save outside these routes: bring the monthly timer in step
/// when the `library` section changed. Called on a blocking thread of the
/// runtime, so the systemd calls run on a task of their own.
pub(super) fn saved(before: &Config, after: &Config) {
    if json!(before.library) != json!(after.library) {
        let c = after.clone();
        tokio::spawn(async move {
            let _ = schedule::sync(&c).await;
        });
    }
}

/// Bring the monthly update timer in step with the settings at startup.
pub(super) async fn start(s: Arc<Session>) {
    setup::adopt_reader(&s).await;
    let c = s.settings().value.clone();
    if let Err(e) = schedule::sync(&c).await {
        eprintln!("{e}");
    }
}

/// `happy-bot-daemon library-update`: the monthly timer's job. Prints the
/// reference result object, notifies about newer editions and plays the
/// outcome's sound; fails when a check or download failed.
pub(super) fn scheduled_main() -> super::Result<()> {
    let config = platform::config_root().join("happy-bot/config.json");
    let profile = preferences::Profile::load(&config, &platform::home())?;
    let c = profile.read().value.clone();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let mut result = updates::scheduled(&c).await;
        match result["action"].as_str() {
            Some("available") => {
                let titles: Vec<&str> = result["available"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|i| i["title"].as_str())
                    .collect();
                let gib = result["bytes"].as_u64().unwrap_or(0) as f64 / (1u64 << 30) as f64;
                let message = format!(
                    "{} ({gib:.2} GiB). Open Happy Bot’s Offline library setup and choose Check now to download.",
                    titles.join(", ")
                );
                let shown = process::text(
                    "notify-send",
                    &[
                        "--app-name=Happy Bot",
                        "--icon=io.github.dragonswithin.happybot",
                        "--",
                        "Newer offline library editions are available",
                        &message,
                    ],
                )
                .await;
                if shown.is_err() {
                    result["ok"] = false.into();
                    result["error"] = "The desktop notification could not be shown.".into();
                }
            }
            Some("downloaded") => sounds::cue(&c.ui, "background").await,
            _ if result["ok"] != true => sounds::cue(&c.ui, "error").await,
            _ => {}
        }
        result
    });
    println!("{result}");
    if result["ok"] == true {
        return Ok(());
    }
    Err(result["error"]
        .as_str()
        .unwrap_or("The update failed.")
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_decoded_once_as_the_archive_names_them() {
        assert_eq!(percent_decode("Windsor%2C_Ontario"), "Windsor,_Ontario");
        assert_eq!(
            percent_decode("Center%252C_Detroit.png"),
            "Center%2C_Detroit.png"
        );
        assert_eq!(percent_decode("Z%C3%BCrich%zz%"), "Zürich%zz%");
    }
}
