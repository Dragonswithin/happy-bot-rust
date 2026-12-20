//! Photo search: the `/photos` routes for `PhotoSetup.qml` and the panel,
//! and the `search_photos` assistant tool (reference `photo_routes.py` and
//! `tools/photo_search.py`).
//!
//! Two sources share the `photos` settings section: the user's Immich
//! (`immich`, connected here or set up by `service`) and Happy Bot's own
//! folder index (`index`, reading each file's own details with `details`
//! and `boxes` and naming places with `places`). Routes:
//! - `GET /photos`: the settings without the key (`has_key`), an Immich found
//!   on this computer when photo search is off (`found`), the own Immich
//!   (`immich`), whether it could run here (`readiness`), its setup job
//!   (`setup`) and the own index (`index`).
//! - `POST /photos/check {url, api_key, sample}`: test a connection; a null
//!   key means the saved one for the same address. With `sample` the newest
//!   few photos come back as thumbnails.
//! - `POST /photos`: save an Immich after checking it, choose `folders`, or
//!   `{enabled:false}` (which deletes the own index).
//! - `POST /photos/immich` starts the own setup job (`photos`), `GET
//!   /photos/immich` follows it and `POST /photos/immich/remove` removes it.
//! - `GET /photos/search?q=&limit=`: never an error; `problem` says why.
//!
//! The user's Immich counts as their own server, so it works under Local
//! Only; a different non-loopback address is declined there. Errors are
//! `400 {"ok":false,"error","code":"invalid"}`.
//!
//! `search_photos` is offered only to models on this computer or the user's
//! own server (photo details stay private) and only while photo search is
//! on. Its thumbnails stay in the daemon (`RECENT`) and reach only the
//! user's screen in the result card.
mod boxes;
mod details;
mod immich;
mod index;
mod places;
mod query;
#[cfg(test)]
mod samples;
mod service;
mod update;

use super::{
    Session,
    api::{Fault, Input, Result},
};
use happy_bot_core::schema::{Config, Model, Photos};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Mutex},
};

pub(super) const NAMES: &[&str] = &["search_photos"];
const DEFAULT_LIMIT: usize = 6;
const MAX_LIMIT: usize = 12;
const RESULT_CHARS: usize = 8000;
static RECENT: Mutex<VecDeque<Value>> = Mutex::new(VecDeque::new());
static ACTIVE: Mutex<Option<Photos>> = Mutex::new(None);

/// The active index follows the latest accepted source, including imports.
/// Starting a search with an older snapshot must never switch the worker back.
pub(super) fn follow(s: &Session, refresh: bool) {
    let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    let settings = s.settings();
    let c = &settings.value;
    let p = &c.photos;
    let changed = active.as_ref() != Some(p);
    if changed {
        RECENT.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    if p.enabled && p.source == "folders" {
        if changed || refresh {
            index::indexer().wake(p.folders.clone(), c.agent.local_only);
        } else {
            index::indexer().offline(c.agent.local_only);
        }
    } else if active
        .as_ref()
        .is_some_and(|old| old.enabled && old.source == "folders")
        || (refresh && p.source == "folders")
    {
        index::indexer().forget();
    }
    *active = Some(p.clone());
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::invalid(message)
}
fn own_origin(c: &Config, url: &str) -> bool {
    let origin = |u: &str| url::Url::parse(u).ok().map(|u| u.origin());
    c.photos.enabled
        && c.photos.source == "immich"
        && origin(&c.photos.url).is_some_and(|o| Some(o) == origin(url))
}
/// Local Only lets through this computer and the user's own Immich.
fn allowed(c: &Config, url: &str) -> Result<()> {
    if c.agent.local_only && !happy_bot_core::loopback(url) && !own_origin(c, url) {
        return Err(invalid(format!(
            "Immich did not answer at {url}: Local only is enabled. This connection was declined. Check the address and that Immich is running."
        )));
    }
    Ok(())
}
fn key(c: &Config, r: &Input, url: &str) -> String {
    match &r.body["api_key"] {
        Value::Null => {
            if c.photos.url == url {
                c.photos.api_key.clone()
            } else {
                String::new()
            }
        }
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
fn setup_job(s: &Session) -> Value {
    let mut job = s.jobs.status("photos");
    if !job["message"].is_string() {
        job["message"] = "".into();
    }
    job.as_object_mut().map(|o| o.remove("ok"));
    job
}
async fn status(s: &Session) -> Result {
    let settings = s.settings();
    let p = &settings.value.photos;
    follow(s, false);
    let mut found = Value::Null;
    if !p.enabled
        && let Some(mut local) = immich::find_local().await
    {
        local["library_folder"] = immich::detect_library(local["url"].as_str().unwrap_or_default())
            .await
            .into();
        found = local;
    }
    Ok(
        json!({"ok":true,"enabled":p.enabled,"source":p.source,"folders":p.folders,"url":p.url,
        "has_key":!p.api_key.is_empty(),"library_folder":p.library_folder,"found":found,
        "immich":service::status().await,"readiness":service::readiness().await,
        "setup":setup_job(s),"index":index::indexer().status()}),
    )
}
fn save(s: &Session, photos: Value) -> Result<()> {
    s.profile()
        .change(|v| {
            v["photos"] = photos;
            Ok(())
        })
        .map_err(|e| invalid(e.message))?;
    Ok(())
}
fn use_folders(s: &Session, r: &Input) -> Result<()> {
    let folders: Option<Vec<String>> = r.body["folders"]
        .as_array()
        .and_then(|a| a.iter().map(|f| f.as_str().map(str::to_owned)).collect());
    let folders = folders
        .filter(|f| !f.is_empty())
        .ok_or_else(|| invalid("Choose at least one folder of photos."))?;
    if let Some(missing) = folders.iter().find(|f| !Path::new(f).is_dir()) {
        return Err(invalid(format!(
            "The folder {missing} is not there. Choose it again."
        )));
    }
    let mut photos = json!(s.settings().value.photos);
    photos["api_key"] = json!(s.settings().value.photos.api_key);
    photos["enabled"] = true.into();
    photos["source"] = "folders".into();
    photos["folders"] = json!(folders);
    save(s, photos)?;
    follow(s, true);
    Ok(())
}
async fn save_immich(s: &Session, r: &Input) -> Result<()> {
    let settings = s.settings();
    let c = &settings.value;
    let url = r.arg("url").trim().trim_end_matches('/').to_owned();
    let key = key(c, r, &url);
    allowed(c, &url)?;
    immich::check(&url, &key).await?;
    save(
        s,
        json!({"enabled":true,"source":"immich","folders":c.photos.folders,"url":url,"api_key":key,"library_folder":r.arg("library_folder").trim()}),
    )?;
    follow(s, false);
    Ok(())
}
fn start_immich(s: Arc<Session>, r: &Input) -> Result {
    let pictures: Option<Vec<String>> = match &r.body["pictures"] {
        Value::Null => Some(vec![]),
        Value::Array(a) => a.iter().map(|p| p.as_str().map(str::to_owned)).collect(),
        _ => None,
    };
    let pictures = pictures.ok_or_else(|| invalid("Choose the folders of pictures for Immich."))?;
    let (email, name, password) = (
        r.arg("email").to_owned(),
        r.arg("name").to_owned(),
        r.arg("password").to_owned(),
    );
    let work = s
        .jobs
        .start("photos", &[], json!({"message":"Checking this computer…"}))
        .map_err(|_| invalid("Immich is already being set up."))?;
    let session = s.clone();
    tokio::spawn(async move {
        let probe = work.probe();
        let result = service::set_up(&email, &name, &password, pictures, |m| {
            probe.update(json!({"message":m}))
        })
        .await
        .and_then(|mut photos| {
            // Keep the chosen folders for a later switch back.
            photos["folders"] = json!(session.settings().value.photos.folders);
            save(&session, photos)?;
            follow(&session, false);
            Ok(json!({"message":"Immich is set up and photo search is on. It is looking at your pictures now; photos show up in searches as it finds them."}))
        });
        work.finish(result);
    });
    Ok(json!({"ok":true,"state":"working","message":"Checking this computer…"}))
}
/// The routes listed in the module header.
pub(super) async fn route(s: Arc<Session>, r: &Input) -> Result {
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/photos") => status(&s).await,
        ("GET", "/photos/immich") => {
            let mut job = setup_job(&s);
            job["ok"] = true.into();
            job["immich"] = service::status().await;
            Ok(job)
        }
        ("GET", _) => search_route(&s, r).await,
        (_, "/photos/check") => {
            let settings = s.settings();
            let c = &settings.value;
            let url = r.arg("url").trim().trim_end_matches('/').to_owned();
            let key = key(c, r, &url);
            allowed(c, &url)?;
            let mut found = immich::check(&url, &key).await?;
            if r.body["sample"] == true {
                let trial = Photos {
                    enabled: true,
                    url: url.clone(),
                    api_key: key,
                    library_folder: r.arg("library_folder").into(),
                    ..Default::default()
                };
                found["sample"] = json!(immich::search(&trial, "photo", 4, true).await?);
            }
            found["ok"] = true.into();
            Ok(found)
        }
        (_, "/photos") => {
            if r.body["enabled"] == false {
                s.profile()
                    .change(|v| {
                        v["photos"]["enabled"] = false.into();
                        Ok(())
                    })
                    .map_err(|e| invalid(e.message))?;
                follow(&s, true);
            } else if r.body["source"] == "folders" {
                use_folders(&s, r)?;
            } else {
                save_immich(&s, r).await?;
            }
            status(&s).await
        }
        (_, "/photos/immich") => start_immich(s, r),
        _ => {
            let ours = service::state();
            let ours = (!ours["folder"].is_null()).then(|| service::url(&ours));
            service::remove(r.flag("delete_data")).await;
            let p = s.settings().value.photos.clone();
            if ours.is_some_and(|u| p.source == "immich" && p.url == u) {
                save(
                    &s,
                    json!({"enabled":false,"source":"immich","folders":p.folders,"url":"","api_key":"","library_folder":""}),
                )?;
            }
            status(&s).await
        }
    }
}
async fn search(c: &Config, text: &str, limit: usize, thumbnails: bool) -> Result<Vec<Value>> {
    let p = &c.photos;
    if !p.enabled {
        return Err(invalid(
            "Photo search is not set up. Set it up in the setup wizard's Photo search step.",
        ));
    }
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Ok(vec![]);
    }
    if p.source == "folders" {
        let folders = p.folders.clone();
        let today = chrono::Local::now().date_naive();
        let text: String = text.chars().take(300).collect();
        return super::api::blocking(move || Ok(index::search(&text, limit, today, &folders)))
            .await;
    }
    allowed(c, &p.url)?;
    immich::search(p, &text, limit, thumbnails).await
}
async fn search_route(s: &Session, r: &Input) -> Result {
    let text = r.arg("q").trim().to_owned();
    let limit: usize = match r.query.get("limit") {
        None => 8,
        Some(v) => v
            .parse::<i64>()
            .map_err(|_| invalid("limit must be a number"))?
            .clamp(1, 24) as usize,
    };
    let settings = s.settings();
    if text.chars().count() < 3 || !settings.value.photos.enabled {
        return Ok(json!({"ok":true,"query":text,"hits":[],"available":false}));
    }
    follow(s, false);
    Ok(match search(&settings.value, &text, limit, true).await {
        _ if settings.value.photos != s.settings().value.photos => {
            json!({"ok":true,"query":text,"hits":[],"available":false})
        }
        Ok(hits) => json!({"ok":true,"query":text,"hits":hits,"available":true}),
        Err(e) => json!({"ok":true,"query":text,"hits":[],"available":true,"problem":e.message}),
    })
}

/// Offered while photo search is on, and only to the user's own models.
pub(super) fn offered(c: &Config, m: &Model, name: &str) -> bool {
    NAMES.contains(&name) && c.photos.enabled && m.private()
}
/// The Immich wording of the tool; the catalog holds the folders wording.
pub(super) fn describe(c: &Config, description: &mut String, args: &mut Value) {
    if c.photos.source != "folders" {
        *description = "Search the user's own photos and videos (their Immich library) by what is in them and who: a description such as 'dog on the beach' or 'birthday cake', a person's name as the user named them in Immich, or both. Returns each photo's file name, date, place and people; the user sees the photos themselves under your answer, so describe what you found rather than listing file names.".into();
        args["properties"]["query"]["description"] =
            "What the photos show, people's names included".into();
    }
}
/// The tool's text for the model, and the card of thumbnails for the user.
pub(super) async fn run(s: &Session, a: &Value) -> Result<(String, Option<Value>)> {
    follow(s, false);
    let settings = s.settings();
    let c = &settings.value;
    let text = a["query"].as_str().unwrap_or_default().trim();
    if text.is_empty() {
        return Err(invalid("Say what the photos show, or whose they are."));
    }
    let limit = match &a["limit"] {
        Value::Null => DEFAULT_LIMIT,
        v => v
            .as_i64()
            .ok_or_else(|| invalid("limit must be a whole number"))?
            .clamp(1, MAX_LIMIT as i64) as usize,
    };
    let hits = search(c, text, limit, true).await?;
    if hits.is_empty() {
        return Ok((if c.photos.source == "folders" {
            "No photo in the user's picture folders matches that. This photo search knows dates, places, cameras and folder or file names only, not what the pictures show."
        } else {
            "No photo in the user's Immich matches that. Try other words, or a person's name as they named them in Immich."
        }.into(), None));
    }
    {
        let mut recent = RECENT.lock().unwrap();
        if s.settings().value.photos != c.photos {
            return Err(invalid(
                "Photo settings changed during this search. Please search again.",
            ));
        }
        for hit in &hits {
            recent.retain(|h| h["id"] != hit["id"]);
            recent.push_back(hit.clone());
        }
        while recent.len() > 64 {
            recent.pop_front();
        }
    }
    let mut listed: Vec<Value> = hits
        .iter()
        .map(|h| json!({"id":h["id"],"file":h["title"],"taken":h["taken"].as_str().unwrap_or("").chars().take(10).collect::<String>(),"place":h["place"],"people":h["people"],"video":h["video"]}))
        .collect();
    let card = json!({"kind":"photos","photos":hits.iter().map(|h| json!({"id":h["id"],"title":h["title"],"taken":h["taken"],"place":h["place"],"thumbnail":h["thumbnail"],"immich_url":h["immich_url"],"location":h["location"],"video":h["video"]})).collect::<Vec<_>>()});
    while !listed.is_empty() {
        let text = json!({"photos":listed,"note":"The user sees these photos as thumbnails under your answer."}).to_string();
        if text.chars().count() <= RESULT_CHARS - 200 {
            return Ok((text, Some(card)));
        }
        listed.pop();
    }
    Ok((
        "The photos found are too many to list. Ask for fewer.".into(),
        None,
    ))
}
/// A photo the latest searches found, by its `id` (for presentation slides).
pub(super) fn remembered(id: &str) -> Option<Value> {
    RECENT
        .lock()
        .unwrap()
        .iter()
        .find(|h| h["id"] == id)
        .cloned()
}
/// Immich's large JPEG preview of a remembered photo.
pub(super) async fn preview(c: &Config, id: &str) -> Result<Vec<u8>> {
    allowed(c, &c.photos.url)?;
    immich::preview(&c.photos, id).await
}
/// `POST /services/immich {action, delete_data}` for `happy-bot immich`.
pub(super) async fn command(r: &Input) -> Result {
    let text = match r.arg("action") {
        "status" => return Ok(json!({"ok":true,"status":service::status().await})),
        "update" => update::update().await?,
        "remove" => {
            let delete = r.flag("delete_data");
            service::remove(delete).await;
            format!(
                "Happy Bot's Immich was removed.{}",
                if delete {
                    ""
                } else {
                    " Its data is kept; remove it again with --delete-data to delete that too."
                }
            )
        }
        _ => return Err(invalid("Choose status, update or remove.")),
    };
    Ok(json!({"ok":true,"message":text}))
}
