//! Web start page and per-login suggestions. Clearing history moves a cutoff.
//! Never change a browser or the desktop's own history database.
use super::{
    Session,
    api::{self, Fault, Input, Result},
    browsers, platform, search, store,
};
use happy_bot_core::{schema::Ui, site_identity};
use serde_json::{Value, json};
use std::{collections::HashSet, path::PathBuf, sync::Mutex};
static WRITE: Mutex<()> = Mutex::new(());

fn file(name: &str) -> PathBuf {
    platform::config_root().join("happy-bot").join(name)
}
fn queries_file() -> PathBuf {
    platform::runtime_root().join("web-searches.json")
}
pub(super) fn revision() -> f64 {
    match store::json(&file("search-cleared-at"), json!(0)) {
        Ok(v) => v.as_f64().filter(|v| *v >= 0.).unwrap_or(f64::MAX),
        Err(_) => f64::MAX,
    }
}
fn queries(since: f64) -> Vec<String> {
    let doc = store::json(&queries_file(), json!(null)).unwrap_or_default();
    if doc["since"].as_f64() != Some(since) {
        return vec![];
    }
    doc["queries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| !s.trim().is_empty() && s.chars().count() <= 512)
        .take(8)
        .map(String::from)
        .collect()
}
fn read_removed() -> Result {
    store::json(&file("recent-dismissed.json"), json!({}))
}
pub(super) fn removed() -> Value {
    read_removed().unwrap_or_default()
}
pub(super) fn clear(s: &Session) -> Result {
    let _guard = WRITE.lock().map_err(|_| store::storage())?;
    let since = store::now();
    store::save(&file("search-cleared-at"), &json!(since))?;
    s.recent.lock().map_err(|_| store::storage())?.clear();
    browsers::forget();
    s.monitor
        .icon
        .publish(json!({"search_clear_revision":since.to_string()}));
    for path in [file("recent-dismissed.json"), queries_file()] {
        match std::fs::remove_file(path) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            _ => return Err(store::storage()),
        }
    }
    Ok(json!({"ok":true,"search_clear_revision":since}))
}

fn remove(s: &Session, r: &Input) -> Result {
    let target = r.arg("target");
    if target.len() > 8192
        || target.contains('\0')
        || !match r.arg("kind") {
            "file" => target.starts_with('/'),
            "website" => site_identity(target).is_some(),
            _ => false,
        }
    {
        return Err(Fault::invalid("Choose a recent file or website."));
    }
    let _guard = WRITE.lock().map_err(|_| store::storage())?;
    let mut data = read_removed()?;
    data.as_object_mut()
        .ok_or_else(store::storage)?
        .insert(target.to_owned(), store::now().into());
    store::save(&file("recent-dismissed.json"), &data)?;
    s.recent
        .lock()
        .map_err(|_| store::storage())?
        .retain(|hit| hit.location != target);
    Ok(api::ok())
}
fn remember(s: &Session, r: &Input) -> Result {
    let raw = r.arg("query");
    let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || raw.chars().count() > 512 || text.chars().any(char::is_control) {
        return Err(Fault::invalid(
            "Choose a search between 1 and 512 characters.",
        ));
    }
    let _guard = WRITE.lock().map_err(|_| store::storage())?;
    let since = revision();
    let c = &s.settings().value;
    if !r.body["revision"].is_null() {
        let sent = r.body["revision"]
            .as_f64()
            .filter(|t| *t >= 0.)
            .ok_or_else(|| Fault::invalid("Invalid search history revision."))?;
        if sent < since {
            return Ok(api::ok());
        }
    }
    if c.history_days == 0 || search::private(&text, c, &s.token, true) {
        return Ok(api::ok());
    }
    let mut list = queries(since);
    let key = text.to_lowercase();
    list.retain(|old| old.to_lowercase() != key);
    list.insert(0, text);
    list.truncate(8);
    store::save(&queries_file(), &json!({"since":since,"queries":list}))?;
    Ok(api::ok())
}
fn change(ui: &mut Value, url: &str, action: &str) -> Result<()> {
    let (key, homepage) = site_identity(url)
        .ok_or_else(|| Fault::invalid("Choose a site with an http or https address."))?;
    let edits = match action {
        "pin" => [Some(true), Some(false)],
        "unpin" => [Some(false), None],
        "hide" => [Some(false), Some(true)],
        "unhide" => [None, Some(false)],
        _ => return Err(Fault::invalid("Choose pin, unpin, hide or unhide.")),
    };
    for (field, want) in ["web_pins", "web_hidden"].into_iter().zip(edits) {
        let Some(want) = want else { continue };
        let items = ui[field].as_array_mut().ok_or_else(store::storage)?;
        let same = |v: &Value| {
            v.as_str()
                .and_then(site_identity)
                .is_some_and(|(k, _)| key == k)
        };
        if !want {
            items.retain(|v| !same(v))
        } else if !items.iter().any(same) {
            items.push(homepage.clone().into())
        }
    }
    Ok(())
}
fn sites(ui: &Ui, ranked: Vec<Value>) -> Vec<Value> {
    let mut seen = ui
        .web_hidden
        .iter()
        .filter_map(|v| site_identity(v).map(|p| p.0))
        .collect::<HashSet<_>>();
    let mut rows = Vec::new();
    for url in &ui.web_pins {
        let Some((host, location)) = site_identity(url) else {
            continue;
        };
        let title = ranked
            .iter()
            .find(|r| r["host"] == host)
            .and_then(|r| r["title"].as_str())
            .unwrap_or(&host);
        rows.push(json!({"host":host,"location":location,"title":title,"pinned":true}));
        seen.insert(host);
    }
    for row in ranked {
        if rows.len() >= 8 {
            break;
        }
        if seen.insert(row["host"].as_str().unwrap_or_default().to_owned()) {
            rows.push(row)
        }
    }
    rows
}

pub(super) fn route(s: &Session, r: &Input) -> Result {
    match r.path.as_str() {
        "/quick/recent/remove" => return remove(s, r),
        "/web/search/remember" => return remember(s, r),
        "/web/site" => {
            s.profile()
                .change(|doc| change(&mut doc["ui"], r.arg("url"), r.arg("action")))?;
        }
        _ => (),
    }
    let before = revision();
    let ranked = browsers::frequent(s, before);
    let settings = s.settings();
    let ui = &settings.value.ui;
    let mut rows = sites(
        ui,
        if ui.search_history && before == revision() {
            ranked
        } else {
            Vec::new()
        },
    );
    if ui.search_bookmarks || ui.search_history {
        browsers::icons(&mut rows)
    }
    let _guard = WRITE.lock().map_err(|_| store::storage())?;
    let since = revision();
    let current = s.settings();
    let ui = &current.value.ui;
    if since != before || !std::sync::Arc::ptr_eq(&settings, &current) {
        rows = sites(ui, vec![])
    }
    let searches = if current.value.history_days > 0 {
        queries(since)
    } else {
        Vec::new()
    };
    Ok(
        json!({"ok":true,"sites":rows,"searches":searches,"history_enabled":ui.search_history,"search_clear_revision":since}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn homepage_only_and_disjoint() {
        let mut ui = json!({"web_pins":[],"web_hidden":[]});
        change(
            &mut ui,
            "https://www.Example.net:443/private?query=x#secret",
            "pin",
        )
        .unwrap();
        change(&mut ui, "http://example.net/other", "pin").unwrap();
        assert_eq!(ui["web_pins"], json!(["https://www.example.net/"]));
        change(&mut ui, "https://example.net/", "hide").unwrap();
        assert_eq!(
            ui,
            json!({"web_pins":[],"web_hidden":["https://example.net/"]})
        );
        change(&mut ui, "https://www.example.net/", "unhide").unwrap();
        assert_eq!(ui["web_hidden"], json!([]));
        for bad in [
            "https://a:b@example.net/",
            "file:///tmp/a",
            "https://example.net/\\a",
            "javascript:alert(1)",
        ] {
            assert!(change(&mut ui, bad, "pin").is_err())
        }
    }
}
