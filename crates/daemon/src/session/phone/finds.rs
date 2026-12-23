//! What a phone can search on this computer besides file names, and opening a result here.
//!
//! `GET /v1/find/KIND?q=` asks one source at a time, so a slow one never holds up the
//! others: `quick` (applications, settings pages, sites, saved chats, calculations and
//! symbols), `recent`, `documents` (by what they say), `photos`, `library` (articles kept
//! on this computer), `web` (only when the person asks for it) and `chats` (by what was
//! said). The desktop's own owners do the searching and keep their limits, switches and
//! Local Only. A source that is not set up answers `available: false`.
//!
//! What comes from the person's own documents, photos, chats and visited sites needs
//! `chat`, like conversations. Opening something on the computer needs `approve`.
use super::{
    super::{
        Session, actions,
        api::{self, Fault, Input, Result},
        history, library, meaning, photos, search, web,
    },
    direct, pictures,
    routes::{Call, allowed},
    shown::{self, Why},
    store::Phone,
};
use happy_bot_core::search::{Action, ActionType, Hit, Kind, query};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

const MOST: usize = 24;

fn asked(path: &str, call: &Call) -> Input {
    let mut input = super::input(path, json!({}));
    input.method = axum::http::Method::GET;
    for key in ["q", "archive", "path"] {
        input.query.insert(key.into(), call.arg(key).to_owned());
    }
    input
}
fn folder(target: &str) -> bool {
    happy_bot_platform::quick::FOLDERS.contains(&target)
}
/// Rows that make sense away from the computer. Typed commands have a call of their own.
fn quick_rows(rows: Vec<Value>, phone: &Phone) -> Vec<Value> {
    rows.into_iter()
        .filter(|row| match row["action"]["type"].as_str() {
            Some("conversation" | "bookmark" | "visited") => phone.permissions.chat,
            Some("launch" | "settings" | "copy" | "character") => true,
            Some("command") => folder(row["action"]["target"].as_str().unwrap_or_default()),
            // A recent document or folder.
            None => phone.permissions.chat && row["location"].is_string(),
            _ => false,
        })
        .collect()
}
pub(super) async fn find(session: &Arc<Session>, phone: &Phone, kind: &str, call: &Call) -> Result {
    let text = query(call.arg("q"));
    if !matches!(kind, "quick" | "library") {
        allowed(phone.permissions.chat, "Chat")?;
    }
    if text.is_empty() && kind != "recent" {
        return Ok(json!({"ok":true,"query":"","available":true,"hits":[]}));
    }
    let found = |hits: Vec<Value>| json!({"ok":true,"query":text,"available":true,"hits":hits});
    match kind {
        "quick" => {
            let rows = actions::quick_results(session.clone(), text.clone(), "all".into()).await?;
            Ok(found(quick_rows(rows, phone)))
        }
        "recent" => Ok(found(quick_rows(
            actions::recent_items(session).await?,
            phone,
        ))),
        "documents" => meaning::route(session.clone(), &asked("/search/documents", call)).await,
        "photos" => {
            let mut answer = photos::route(session.clone(), &asked("/photos/search", call)).await?;
            answer["kind"] = "photos".into();
            answer["photos"] = answer["hits"].take();
            for photo in answer["photos"].as_array_mut().into_iter().flatten() {
                // The photo itself, when it is a file on this computer.
                let file = photo["location"].as_str().unwrap_or_default();
                photo["full"] = json!(shown::issue(Path::new(file), &phone.id, Why::Shown));
                if let Some(fields) = photo.as_object_mut() {
                    fields.remove("immich_url");
                }
            }
            pictures::replace(&mut answer, &phone.id);
            answer["hits"] = answer["photos"].take();
            Ok(answer)
        }
        "library" => match library::route(session.clone(), &asked("/library/search", call)).await {
            Err(e) if e.code == "not_configured" => {
                Ok(json!({"ok":true,"query":text,"available":false,"hits":[]}))
            }
            other => other,
        },
        "web" => match search::web(session, &text, 10).await {
            Ok(hits) => Ok(found(hits)),
            Err(e) if matches!(e.code, "not_configured" | "disabled") => {
                Ok(json!({"ok":true,"query":text,"available":false,"hits":[]}))
            }
            Err(e) => Err(e),
        },
        "chats" => {
            let session = session.clone();
            api::blocking(move || history::said(&session, &text, MOST)).await
        }
        _ => Err(Fault::new("unknown", "unknown endpoint")),
    }
}
/// `POST /v1/find/recent/remove` `{kind, target}`: takes a file or a website out of the
/// recent list. The file itself stays.
pub(super) async fn forget(session: &Arc<Session>, call: &Call) -> Result {
    let body = json!({"kind":call.arg("kind"),"target":call.arg("target")});
    let (session, request) = (session.clone(), super::input("/quick/recent/remove", body));
    api::blocking(move || web::route(&session, &request)).await
}
/// `GET /v1/find/photos/ID`: a large preview of a photo in the person's photo server.
pub(super) async fn photo(
    session: &Session,
    phone: &Phone,
    id: &str,
) -> Result<(Vec<u8>, &'static str)> {
    allowed(phone.permissions.chat, "Chat")?;
    let bytes = photos::preview(&session.settings().value, id).await?;
    let kind = pictures::kind(&bytes)
        .ok_or_else(|| Fault::failed("The photo server did not send a picture."))?;
    Ok((bytes, kind))
}
/// `GET /v1/library?archive=&path=`: the words of one article.
pub(super) async fn article(session: &Arc<Session>, call: &Call) -> Result {
    library::route(session.clone(), &asked("/library/article", call)).await
}

/// `POST /v1/open`: shows something on the computer's screen. `{url}` is a web address,
/// `{id, location}` a file or folder from a search, `{action}` a result's own action.
pub(super) async fn open(session: &Session, phone: &Phone, call: &Call) -> Result {
    let (tool, args) = if let Some(url) = call.body["url"].as_str() {
        let action = Action {
            kind: ActionType::Bookmark,
            target: url.to_owned(),
        };
        actions::quick_action(session, action).await?;
        ("open_url", json!({"url":url}))
    } else if let Some(location) = call.body["location"].as_str() {
        let hit = Hit {
            id: call.arg("id").to_owned(),
            title: String::new(),
            location: location.to_owned(),
            snippet: String::new(),
            kind: Kind::File,
        };
        actions::open_hit(session, hit).await?;
        ("open_file", json!({"path":location}))
    } else {
        let action: Action = serde_json::from_value(call.body["action"].clone())
            .map_err(|_| Fault::invalid("Choose what to open."))?;
        // Typed commands have their own call, which asks before what cannot be undone.
        let fine = action.kind == ActionType::Command && folder(&action.target)
            || matches!(
                action.kind,
                ActionType::Open
                    | ActionType::Launch
                    | ActionType::Settings
                    | ActionType::Reveal
                    | ActionType::Bookmark
                    | ActionType::Visited
            );
        if !fine {
            return Err(Fault::invalid("That cannot be opened from a phone."));
        }
        let args = json!({"action":action});
        actions::quick_action(session, action).await?;
        ("open_on_computer", args)
    };
    direct::noted(phone, tool, &args)?;
    Ok(api::ok())
}
