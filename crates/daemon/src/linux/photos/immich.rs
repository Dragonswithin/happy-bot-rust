//! Searching the user's photos through their Immich server (reference
//! `photo_library.py`).
//!
//! Immich keeps the library and understands it with its own machine
//! learning: Smart Search matches a description, and the people the user
//! named narrow a search. Happy Bot only asks it. The API key goes as
//! `x-api-key` to the configured origin only (`network::client`: no
//! redirects, no proxy) and never leaves the daemon: hits carry thumbnails as
//! `data:` URLs fetched here.
//!
//! `find_local` probes the usual loopback addresses by Immich's public
//! version endpoint and `detect_library` reads the server container's `/data`
//! mount through Podman or Docker, to suggest settings. `check` tests an
//! address and key with errors the user can act on. Each request waits at
//! most `TIMEOUT`; answers are bounded. Everything is async on the caller's
//! task.
use super::super::{
    api::{Fault, Result},
    network, process,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use happy_bot_core::schema::Photos;
use regex::Regex;
use serde_json::{Value, json};
use std::{path::Path, sync::LazyLock, time::Duration};

pub(super) const REQUIRED_PERMISSIONS: [&str; 3] = ["asset.read", "asset.view", "person.read"];
const LOCAL_ADDRESSES: [&str; 2] = ["http://127.0.0.1:2283", "http://localhost:2283"];
const CONTAINER_DATA: &str = "/data";
const TIMEOUT: Duration = Duration::from_secs(15);
const THUMBNAIL_BYTES: usize = 200_000;
const PREVIEW_BYTES: usize = 15_000_000;
const MAX_QUERY_CHARS: usize = 300;

/// Immich could not be reached or used; the message says what to do.
pub(super) fn problem(message: impl Into<String>) -> Fault {
    Fault::invalid(message)
}
async fn request(
    url: &str,
    key: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
    limit: usize,
) -> Result<(Vec<u8>, String)> {
    let base = url.trim_end_matches('/');
    let unanswered = |reason: &str| {
        problem(format!(
            "Immich did not answer at {url}: {reason}. Check the address and that Immich is running."
        ))
    };
    let address = network::endpoint(&format!("{base}/api{path}"))
        .map_err(|_| unanswered("invalid address"))?;
    let client = network::client(&address, TIMEOUT)?;
    let mut req = if method == "POST" {
        client.post(address)
    } else {
        client.get(address)
    };
    req = req.header("Accept", "application/json");
    if !key.is_empty() {
        req = req.header("x-api-key", key);
    }
    if let Some(body) = body {
        req = req.json(&body);
    }
    let response = req.send().await.map_err(|e| {
        unanswered(if e.is_timeout() {
            "timed out"
        } else {
            "connection refused or unreachable"
        })
    })?;
    let code = response.status().as_u16();
    if matches!(code, 401 | 403) {
        return Err(problem(
            "Immich did not accept this API key, or it lacks a permission. Create a new one in Immich (Account settings → API keys).",
        ));
    }
    if !response.status().is_success() {
        return Err(problem(format!("Immich answered with an error ({code}).")));
    }
    let kind = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned();
    let data = network::read(response, limit + 1)
        .await
        .map_err(|_| unanswered("the answer was too large"))?;
    Ok((data, kind))
}
async fn api(url: &str, key: &str, method: &str, path: &str, body: Option<Value>) -> Result {
    let (data, _) = request(url, key, method, path, body, 20_000_000).await?;
    if data.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&data).map_err(|_| {
        problem(format!(
            "Immich did not answer at {url}: unreadable answer. Check the address and that Immich is running."
        ))
    })
}
/// Immich's version at `url` (a public endpoint).
pub(super) async fn version(url: &str) -> Result<String> {
    let found = api(url, "", "GET", "/server/version", None).await?;
    if !found.is_object() || found.get("major").is_none() {
        return Err(problem(format!("{url} did not answer like Immich.")));
    }
    let n = |k: &str| found[k].as_i64().unwrap_or(0);
    Ok(format!("{}.{}.{}", n("major"), n("minor"), n("patch")))
}
/// The loopback addresses probed for an Immich on this computer. Tests
/// replace them with `HAPPY_BOT_IMMICH_ADDRESSES` (loopback only), so a
/// real Immich on the development machine is never contacted.
fn local_addresses() -> Vec<String> {
    match std::env::var("HAPPY_BOT_IMMICH_ADDRESSES") {
        Ok(list) => list
            .split(',')
            .filter(|a| happy_bot_core::loopback(a))
            .map(str::to_owned)
            .collect(),
        Err(_) => LOCAL_ADDRESSES.map(str::to_owned).to_vec(),
    }
}
/// `{"url","version"}` of an Immich at its usual local address.
pub(super) async fn find_local() -> Option<Value> {
    for url in local_addresses() {
        if let Ok(v) = version(&url).await {
            return Some(json!({"url":url,"version":v}));
        }
    }
    None
}
/// Where a local Immich keeps `/data` on this computer, from its server
/// container's mounts; "" when unknown.
pub(super) async fn detect_library(url: &str) -> String {
    if !happy_bot_core::loopback(url) {
        return String::new();
    }
    for engine in ["podman", "docker"] {
        let Ok(names) = process::text(engine, &["ps", "--format", "{{.Names}}"]).await else {
            continue;
        };
        for name in names
            .split_whitespace()
            .filter(|n| n.contains("immich") && n.contains("server"))
        {
            let Ok(mounts) =
                process::text(engine, &["inspect", name, "--format", "{{json .Mounts}}"]).await
            else {
                continue;
            };
            let mounts: Value = serde_json::from_str(&mounts).unwrap_or_default();
            for m in mounts.as_array().into_iter().flatten() {
                if let Some(source) = m["Source"].as_str()
                    && m["Destination"] == CONTAINER_DATA
                    && Path::new(source).is_dir()
                {
                    return source.to_owned();
                }
            }
        }
    }
    String::new()
}
/// Test an address and key: `{"version","smart_search","faces","key_name"}`.
pub(super) async fn check(url: &str, key: &str) -> Result {
    if network::endpoint(url.trim_end_matches('/')).is_err() {
        return Err(problem(
            "Type Immich's address, such as http://127.0.0.1:2283.",
        ));
    }
    let found = version(url).await?;
    if key.is_empty() {
        return Err(problem("Paste the API key you created in Immich."));
    }
    let me = api(url, key, "GET", "/api-keys/me", None).await?;
    let granted: Vec<&str> = me["permissions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let missing: Vec<&str> = REQUIRED_PERMISSIONS
        .into_iter()
        .filter(|p| !granted.contains(&"all") && !granted.contains(p))
        .collect();
    if !missing.is_empty() {
        return Err(problem(format!(
            "This API key is missing the permission(s) {}. In Immich, edit the key (or make a new one) and tick them.",
            missing.join(", ")
        )));
    }
    let features = api(url, "", "GET", "/server/features", None).await?;
    if features["smartSearch"] != true {
        return Err(problem(
            "Smart Search is turned off in this Immich. Turn it on in Immich: Administration → Settings → Machine Learning → Smart Search.",
        ));
    }
    Ok(
        json!({"version":found,"smart_search":true,"faces":features["facialRecognition"]==true,"key_name":me["name"].as_str().unwrap_or("")}),
    )
}
/// The photo's file on this computer, or "" when it is not here.
pub(super) fn local_path(photos: &Photos, original: &str) -> String {
    let candidate = if !photos.library_folder.is_empty()
        && (original == CONTAINER_DATA || original.starts_with("/data/"))
    {
        Path::new(&photos.library_folder)
            .join(original[CONTAINER_DATA.len()..].trim_start_matches('/'))
    } else if happy_bot_core::loopback(&photos.url) && !original.is_empty() {
        Path::new(original).to_path_buf() // an external library mounted at the same path
    } else {
        return String::new();
    };
    if candidate.is_absolute() && candidate.is_file() {
        candidate.to_string_lossy().into_owned()
    } else {
        String::new()
    }
}
fn quote(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}
/// People named in Immich whose name is in `query`, and the words left over.
async fn people(url: &str, key: &str, query: &str) -> Result<(Vec<String>, String)> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\w'-]+").unwrap());
    static FILLER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(photos?|pictures?|pics?|of|with|and|show|me|find|my)\b").unwrap()
    });
    let lower = query.to_lowercase();
    let mut ids: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut tried = std::collections::BTreeSet::new();
    for word in WORD.find_iter(query).map(|m| m.as_str()) {
        if word.chars().count() < 2
            || !word.chars().next().is_some_and(char::is_alphabetic)
            || !tried.insert(word.to_owned())
        {
            continue;
        }
        let found = api(
            url,
            key,
            "GET",
            &format!("/search/person?name={}", quote(word)),
            None,
        )
        .await?;
        for person in found.as_array().into_iter().flatten() {
            let name = person["name"].as_str().unwrap_or_default();
            let id = person["id"].as_str().unwrap_or_default();
            if !name.is_empty()
                && person["isHidden"] != true
                && lower.contains(&name.to_lowercase())
                && !ids.iter().any(|i| i == id)
            {
                ids.push(id.to_owned());
                names.push(name.to_owned());
            }
        }
    }
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    names.dedup();
    let mut rest = query.to_owned();
    for name in &names {
        rest = Regex::new(&format!("(?i){}", regex::escape(name)))
            .map(|r| r.replace_all(&rest, " ").into_owned())
            .unwrap_or(rest);
    }
    let rest = FILLER.replace_all(&rest, " ");
    Ok((ids, rest.split_whitespace().collect::<Vec<_>>().join(" ")))
}
async fn thumbnail(url: &str, key: &str, asset: &str) -> String {
    let Ok((data, kind)) = request(
        url,
        key,
        "GET",
        &format!("/assets/{}/thumbnail?size=thumbnail", quote(asset)),
        None,
        THUMBNAIL_BYTES,
    )
    .await
    else {
        return String::new();
    };
    if data.len() > THUMBNAIL_BYTES || !kind.starts_with("image/") {
        return String::new();
    }
    format!("data:{kind};base64,{}", STANDARD.encode(data))
}
/// Immich's large JPEG preview of a photo, for a presentation slide.
pub(super) async fn preview(photos: &Photos, asset: &str) -> Result<Vec<u8>> {
    if !photos.enabled || photos.source != "immich" || photos.url.is_empty() {
        return Err(problem("Immich is not set up for photo search"));
    }
    let (data, kind) = request(
        &photos.url,
        &photos.api_key,
        "GET",
        &format!("/assets/{}/thumbnail?size=preview", quote(asset)),
        None,
        PREVIEW_BYTES,
    )
    .await?;
    if data.len() > PREVIEW_BYTES || !kind.starts_with("image/") {
        return Err(problem("Immich's preview of that photo could not be used"));
    }
    Ok(data)
}
/// Photos matching `query` in Immich, best first.
pub(super) async fn search(
    photos: &Photos,
    query: &str,
    limit: usize,
    thumbnails: bool,
) -> Result<Vec<Value>> {
    let query: String = query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_QUERY_CHARS)
        .collect();
    if query.is_empty() {
        return Ok(vec![]);
    }
    let (url, key) = (photos.url.as_str(), photos.api_key.as_str());
    let (ids, rest) = people(url, key, &query).await?;
    let mut body = json!({"size":limit.clamp(1, 50),"withExif":true});
    if !ids.is_empty() {
        body["personIds"] = json!(ids);
    }
    let found = if !rest.is_empty() || ids.is_empty() {
        body["query"] = json!(if rest.is_empty() { &query } else { &rest });
        api(url, key, "POST", "/search/smart", Some(body)).await?
    } else {
        body["order"] = json!("desc");
        api(url, key, "POST", "/search/metadata", Some(body)).await?
    };
    let mut hits = vec![];
    for item in found["assets"]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .take(limit)
    {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        let exif = &item["exifInfo"];
        let place = [&exif["city"], &exif["country"]]
            .iter()
            .filter_map(|v| v.as_str().filter(|s| !s.is_empty()))
            .collect::<Vec<_>>()
            .join(", ");
        let taken = ["localDateTime", "dateTimeOriginal", "fileCreatedAt"]
            .iter()
            .find_map(|k| {
                if *k == "dateTimeOriginal" {
                    &exif[*k]
                } else {
                    &item[*k]
                }
                .as_str()
                .filter(|s| !s.is_empty())
            })
            .unwrap_or_default();
        let people: Vec<&str> = item["people"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p["name"].as_str().filter(|s| !s.is_empty()))
            .collect();
        hits.push(
            json!({"kind":"photo","id":id,"title":item["originalFileName"].as_str().unwrap_or(""),
            "taken":taken,"place":place,"people":people,"video":item["type"]=="VIDEO",
            "immich_url":format!("{url}/photos/{id}"),
            "location":local_path(photos, item["originalPath"].as_str().unwrap_or_default()),
            "thumbnail":if thumbnails { thumbnail(url, key, id).await } else { String::new() }}),
        );
    }
    Ok(hits)
}
