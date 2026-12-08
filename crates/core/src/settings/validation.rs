//! Domain checks for fields supplied by existing saved configurations.
use super::{Checked, fields, object, text, valid};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::{Component, Path, PathBuf},
};

fn integer(value: &Value, low: i64, high: i64) -> bool {
    value.as_i64().is_some_and(|n| (low..=high).contains(&n))
}
fn names(list: &Value) -> String {
    list.as_array()
        .unwrap()
        .iter()
        .map(text)
        .collect::<Vec<_>>()
        .join(", ")
}
fn listed(v: &Value, allowed: &Value) -> bool {
    allowed.as_array().is_some_and(|a| a.contains(v))
}
fn strings(v: &Value) -> bool {
    v.as_array().is_some_and(|a| a.iter().all(Value::is_string))
}
fn unique(list: &mut Value) -> Checked<()> {
    valid(strings(list), "expected a list of strings")?;
    let mut seen = BTreeSet::new();
    list.as_array_mut()
        .unwrap()
        .retain(|v| seen.insert(text(v).to_owned()));
    Ok(())
}
fn trim(v: &mut Value) {
    if let Some(t) = v.as_str() {
        *v = json!(t.trim())
    }
}
fn path(value: &str, home: &Path, normalize: bool) -> String {
    let expanded = if value == "~" {
        home.to_owned()
    } else if let Some(tail) = value.strip_prefix("~/") {
        home.join(tail)
    } else {
        PathBuf::from(value)
    };
    if !normalize {
        return expanded.display().to_string();
    }
    let mut result = PathBuf::new();
    for c in expanded.components() {
        match c {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            _ => result.push(c),
        }
    }
    result.display().to_string()
}
fn web(v: &Value) -> bool {
    text(v)
        .parse::<http::Uri>()
        .is_ok_and(|u| matches!(u.scheme_str(), Some("http" | "https")) && u.host().is_some())
}
fn name_valid(name: &str, limit: usize, spaces: bool) -> bool {
    !name.is_empty()
        && name.len() <= limit
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b) || spaces && b == b' ')
}
fn entries(s: &mut Value, schema: &Value) -> Checked<()> {
    for (name, m) in fields(&mut s["models"])? {
        let where_ = format!("model '{name}'");
        valid(
            name_valid(name, 64, false),
            format!("{where_}: names use letters, digits, '_', '.' or '-' (max 64)"),
        )?;
        valid(
            listed(&m["provider"], &schema["providers"]),
            format!(
                "{where_}: 'provider' must be one of {}",
                names(&schema["providers"])
            ),
        )?;
        for k in [
            "input_price",
            "output_price",
            "cache_read_price",
            "cache_write_price",
        ] {
            if let Some(price) = m.get(k) {
                valid(
                    price.as_f64().is_some_and(|v| (0.0..=10000.0).contains(&v)),
                    format!("{where_}: '{k}' must be a number from 0 (per million tokens)"),
                )?
            }
        }
        valid(
            integer(&m["context_window"], 1024, 10_000_000) || m["context_window"] == 0,
            format!(
                "{where_}: 'context_window' must be 0 (unknown) or a whole number of tokens from 1024 to 10000000"
            ),
        )?;
        valid(
            m["monthly_cap"]
                .as_f64()
                .is_some_and(|v| (0.0..=1e6).contains(&v)),
            format!("{where_}: 'monthly_cap' must be a number, 0 for no limit"),
        )?;
        valid(
            integer(&m["max_reply_tokens"], 0, 1_000_000),
            format!("{where_}: max_reply_tokens must be a whole number from 0 to 1,000,000"),
        )?;
        let headers = std::mem::take(fields(&mut m["headers"])?);
        for (k, v) in headers {
            valid(
                !k.trim().is_empty() && v.is_string(),
                format!("{where_}: 'headers' must map header names to text values"),
            )?;
            m["headers"][k.trim()] = v;
        }
        let prof = &m["routing_profile"];
        if prof.get("identity").is_some() {
            valid(
                matches!(text(&prof["tools"]), "verified" | "unknown" | "limited"),
                format!("{where_}: invalid tool capability"),
            )?;
            valid(
                matches!(text(&prof["picture"]), "pass" | "skip" | "warn" | "fail"),
                format!("{where_}: invalid compatibility result"),
            )?;
            for k in [
                "reply_ms",
                "first_text_ms",
                "warm_first_text_ms",
                "cold_first_text_ms",
            ] {
                if let Some(t) = prof.get(k) {
                    valid(
                        integer(t, 0, 86_400_000),
                        format!("{where_}: invalid reply time"),
                    )?;
                }
            }
        }
    }
    for (name, server) in object(&s["tool_servers"])? {
        valid(
            name_valid(name, 64, false),
            format!("tool server '{name}': names use letters, digits, '_', '.' or '-' (max 64)"),
        )?;
        valid(
            strings(&server["args"]) && (server["tools"].is_null() || strings(&server["tools"])),
            format!("invalid arguments or tools for '{name}'"),
        )?;
        valid(
            server["url"] == ""
                || text(&server["url"]).starts_with("http://")
                || text(&server["url"]).starts_with("https://"),
            format!("tool server '{name}': 'url' must start with http:// or https://"),
        )?;
        for k in ["env", "headers"] {
            valid(
                object(&server[k])?.values().all(Value::is_string),
                format!(
                    "tool server '{name}': '{k}' must map {} to text values",
                    if k == "env" { "names" } else { "header names" }
                ),
            )?
        }
    }
    Ok(())
}
fn agent(s: &mut Value, schema: &Value) -> Checked<()> {
    for (k, lo, hi) in [
        ("max_steps", 5, 200),
        ("notify_after_seconds", 0, 3600),
        ("command_timeout_seconds", 5, 1800),
    ] {
        valid(
            integer(&s[k], lo, hi),
            format!("'agent': '{k}' must be a whole number from {lo} to {hi}"),
        )?;
    }
    valid(
        text(&s["instructions"]).chars().count() <= 4000,
        "'agent': 'instructions' may be at most 4000 characters",
    )?;
    valid(
        matches!(text(&s["app_context"]), "off" | "local" | "any"),
        "'agent': 'app_context' must be one of off, local, any",
    )?;
    valid(
        s["terminal"] == "" || listed(&s["terminal"], &schema["terminals"]),
        format!(
            "'agent': 'terminal' must be empty (automatic) or one of {}",
            names(&schema["terminals"])
        ),
    )?;
    let groups = &mut s["disabled_tool_groups"];
    unique(groups)?;
    let groups = groups.as_array_mut().unwrap();
    for g in groups.iter() {
        valid(
            listed(g, &schema["tool_groups"]),
            format!(
                "'agent': unknown tool group '{}' (known: {})",
                text(g),
                names(&schema["tool_groups"])
            ),
        )?;
    }
    groups.sort_by(|a, b| text(a).cmp(text(b)));
    let facts = s["remembered_facts"].as_array().unwrap();
    valid(
        facts.len() <= 100,
        "Remembered facts must be a list of at most 100 entries.",
    )?;
    let mut seen = BTreeSet::new();
    let mut prompts = BTreeSet::new();
    for f in facts {
        valid(
            f["local_only"].is_boolean(),
            "Choose whether the fact is local only.",
        )?;
        valid(
            matches!(
                f["prompt"].as_str(),
                Some("" | "name" | "language" | "units")
            ),
            "Unknown remembered fact prompt.",
        )?;
        valid(
            f["prompt"] == "" || prompts.insert(text(&f["prompt"])),
            "This prompt already has a saved answer.",
        )?;
        valid(
            seen.insert((text(&f["prompt"]), text(&f["text"]).to_lowercase())),
            "That fact is already remembered.",
        )?;
    }
    Ok(())
}
fn storage(s: &mut Value, home: &Path) -> Checked<()> {
    for (k, v) in fields(&mut s["storage"])? {
        valid(
            text(v).len() <= 4096 && !text(v).contains('\0'),
            format!("storage.{k} must be a folder path"),
        )?;
        let p = path(text(v).trim(), home, true);
        valid(
            p.is_empty() || Path::new(&p).is_absolute(),
            format!("storage.{k} must be an absolute path"),
        )?;
        *v = json!(p);
    }
    for (k, v) in fields(&mut s["personal"])? {
        let p = text(v).trim();
        valid(
            p.is_empty() || p.starts_with(['~', '/']),
            format!("'personal': '{k}' must be empty or an absolute path"),
        )?;
        *v = json!(path(p, home, false));
    }
    for k in ["folders", "books"] {
        unique(&mut s["library"][k])?;
    }
    valid(
        s["library"]["folders"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| text(v).starts_with('/')),
        "'library.folders' must be absolute paths",
    )?;
    valid(
        s["library"]["books"].as_array().unwrap().iter().all(|v| {
            text(v)
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
                && name_valid(text(v), usize::MAX, false)
        }),
        "'library.books' must be Kiwix book names such as wikipedia_en_all_nopic",
    )?;
    let routines = std::mem::take(fields(&mut s["routines"])?);
    for (name, mut r) in routines {
        valid(
            name_valid(&name, 60, true) && !name.trim().is_empty(),
            "invalid routine name",
        )?;
        for (k, v) in fields(&mut r)? {
            if k != "watch_folder" {
                trim(v)
            }
        }
        valid(
            !text(&r["request"]).is_empty() && text(&r["request"]).chars().count() <= 2000,
            format!("routine '{name}': 'request' must be text of 1 to 2000 characters"),
        )?;
        let p = path(text(&r["watch_folder"]), home, false);
        valid(
            p.is_empty() || p.starts_with('/'),
            format!("routine '{name}': 'watch_folder' must be empty or an absolute path"),
        )?;
        r["watch_folder"] = json!(p);
        valid(
            integer(&r["battery_below"], 0, 99),
            "invalid routine battery threshold",
        )?;
        s["routines"][name.trim()] = r;
    }
    for (name, wins) in fields(&mut s["layouts"])? {
        valid(name_valid(name, 60, true), "invalid layout name")?;
        let list = wins
            .as_array_mut()
            .ok_or_else(|| format!("layout '{name}' must list 1 to 50 windows"))?;
        valid(
            (1..=50).contains(&list.len()),
            format!("layout '{name}' must list 1 to 50 windows"),
        )?;
        for w in list {
            valid(
                !text(&w["app"]).is_empty(),
                format!("layout '{name}': every window needs its application ('app')"),
            )?;
            let mut out = json!({"app":w["app"]});
            for k in ["x", "y", "width", "height"] {
                valid(
                    integer(&w[k], -100000, 100000),
                    format!("layout '{name}': '{k}' must be a whole number of pixels"),
                )?;
                out[k] = w[k].clone();
            }
            *w = out;
        }
    }
    Ok(())
}
fn feature_groups(s: &mut Value, schema: &Value) -> Checked<()> {
    for group in ["photos", "pictures", "home"] {
        let g = &mut s[group];
        for k in ["api_key", "model", "token"] {
            if let Some(v) = g.get_mut(k) {
                trim(v)
            }
        }
        if group == "home" {
            trim(&mut g["url"])
        }
        g["url"] = json!(text(&g["url"]).trim_end_matches('/'));
        valid(
            g["url"] == "" || web(&g["url"]),
            format!("{group}.url must be an http:// or https:// address"),
        )?;
    }
    let photo = &mut s["photos"];
    unique(&mut photo["folders"])?;
    let folders = photo["folders"].as_array_mut().unwrap();
    valid(
        folders.len() <= 20 && folders.iter().all(|v| text(v).starts_with('/')),
        "photos.folders must be a list of at most 20 absolute folders",
    )?;
    for v in folders {
        *v = json!(path(text(v), Path::new("/"), true))
    }
    unique(&mut photo["folders"])?;
    valid(
        matches!(text(&photo["source"]), "immich" | "folders"),
        "photos.source must be \"immich\" or \"folders\"",
    )?;
    if photo["enabled"] == true {
        if photo["source"] == "immich" {
            valid(
                photo["url"] != "" && photo["api_key"] != "",
                "photos: an address and an API key are needed to turn photo search on",
            )?
        } else {
            valid(
                !photo["folders"].as_array().unwrap().is_empty(),
                "photos: choose at least one folder of photos",
            )?
        }
    }
    let pics = &s["pictures"];
    valid(
        listed(&pics["service"], &schema["picture_services"])
            && matches!(text(&pics["quality"]), "standard" | "higher"),
        "invalid picture service or quality",
    )?;
    valid(
        pics["enabled"] != true || pics["url"] != "",
        "pictures: an address is needed to turn picture making on",
    )?;
    valid(
        s["office"]["suite"] == "" || listed(&s["office"]["suite"], &schema["office_suites"]),
        "'office': unknown suite",
    )?;
    let voice = &s["voice"];
    valid(
        matches!(
            text(&voice["input_engine"]),
            "service" | "whisper_cli" | "live_dbus"
        ),
        "Choose a supported speech input.",
    )?;
    valid(
        matches!(text(&voice["speech_engine"]), "dispatcher" | "piper"),
        "Choose Speech Dispatcher or Piper.",
    )?;
    valid(
        integer(&voice["piper_speaker"], 0, 9999),
        "'voice': 'piper_speaker' must be a speaker number from 0",
    )?;
    valid(
        voice["base_url"] == ""
            || text(&voice["base_url"]).starts_with("http://")
            || text(&voice["base_url"]).starts_with("https://"),
        "'voice': 'base_url' must start with http:// or https://",
    )?;
    let lang = text(&voice["language"]);
    valid(
        lang.is_empty()
            || (2..=3).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase()),
        "'voice': 'language' must be a two- or three-letter code such as en",
    )?;
    for a in fields(&mut s["pim"])?.values_mut() {
        for v in fields(a)?.values_mut() {
            trim(v)
        }
    }
    let dav = &mut s["pim"]["dav"];
    for k in ["calendars", "address_books"] {
        unique(&mut dav[k])?;
        let list = dav[k].as_array().unwrap();
        valid(
            list.len() <= 50 && list.iter().all(web),
            format!("pim.dav.{k} must be a list of web addresses"),
        )?;
    }
    valid(
        dav["default_calendar"] == "" || listed(&dav["default_calendar"], &dav["calendars"]),
        "pim.dav.default_calendar must be one of the chosen calendars",
    )?;
    let mail = &s["pim"]["mail"];
    for name in ["imap", "smtp"] {
        valid(
            integer(&mail[format!("{name}_port")], 1, 65535),
            format!("pim.mail.{name}_port must be a port number"),
        )?;
        valid(
            matches!(text(&mail[format!("{name}_security")]), "ssl" | "starttls"),
            format!("pim.mail.{name}_security must be ssl or starttls"),
        )?;
    }
    let idx = &mut s["semantic_search"];
    unique(&mut idx["folders"])?;
    let folders = idx["folders"].as_array().unwrap();
    valid(
        integer(&idx["max_chars"], 10000, 5000000),
        "Choose how much text to read from each document.",
    )?;
    valid(
        integer(&idx["max_file_mb"], 0, 100000),
        "Choose a largest file size from 0 (no limit) to 100000 MB.",
    )?;
    valid(
        folders.len() <= 32
            && folders
                .iter()
                .all(|v| text(v).starts_with('/') && !text(v).contains('\0'))
            && (idx["model"] == "" && folders.is_empty()
                || listed(&idx["model"], &schema["index_models"]) && !folders.is_empty()),
        "Choose document folders and a supported file search model.",
    )?;
    Ok(())
}
pub(super) fn check(s: &mut Value, schema: &Value, home: &Path) -> Checked<()> {
    entries(s, schema)?;
    agent(&mut s["agent"], schema)?;
    storage(s, home)?;
    feature_groups(s, schema)
}
