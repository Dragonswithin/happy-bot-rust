//! Check JSON shapes before Serde can interpret an array as a positional struct.
//! The reference accepts a few historical nulls and ignores obsolete benchmarks.
use super::{Checked, valid};
use crate::schema::Config;
use serde_json::{Value, json};

pub(super) fn config(bytes: &[u8]) -> Checked<Config> {
    let mut raw: Value = serde_json::from_slice(bytes).map_err(|error| {
        format!(
            "could not read config.json: invalid JSON at line {}, column {}",
            error.line(),
            error.column()
        )
    })?;
    valid(
        raw.is_object(),
        "config.json must contain a settings object",
    )?;
    for key in [
        "agent",
        "ui",
        "personal",
        "voice",
        "library",
        "office",
        "home",
        "pim",
        "semantic_search",
    ] {
        object(&raw, key, false)?;
    }
    if let Some(input) = raw.as_object_mut() {
        if input.contains_key("library") {
            // A newer library group supersedes the obsolete single-book shape.
            input.remove("wikipedia");
        } else {
            object(&raw, "wikipedia", false)?;
        }
    }
    for key in ["storage", "photos", "pictures"] {
        object(&raw, key, true)?;
    }
    for key in ["dav", "mail"] {
        object(&raw["pim"], key, true)?;
    }
    for group in ["models", "tool_servers", "roles", "routines"] {
        if let Some(map) = raw[group].as_object() {
            valid(
                map.values().all(Value::is_object),
                format!("{group} entries must be objects"),
            )?;
        }
    }
    not_null(&raw["agent"], "agent", &["remembered_facts"])?;
    if let Some(facts) = raw["agent"]["remembered_facts"].as_array() {
        valid(
            facts.iter().all(|v| v.is_string() || v.is_object()),
            "Remembered facts must be text or objects.",
        )?;
    }
    not_null(
        &raw["storage"],
        "storage",
        &["archives", "models", "pictures"],
    )?;
    not_null(&raw["ui"], "ui", &["event_sounds", "robot_sounds"])?;
    if let Some(events) = raw["ui"]["event_sounds"].as_object() {
        for sound in events.values() {
            valid(sound.is_object(), "ui.event_sounds entries must be objects")?;
            not_null(sound, "ui.event_sounds", &["enabled", "theme"])?;
        }
    }
    if let Some(layouts) = raw["layouts"].as_object() {
        for windows in layouts.values().filter_map(Value::as_array) {
            valid(
                windows.iter().all(Value::is_object),
                "layouts must contain window objects",
            )?;
        }
    }
    if let Some(models) = raw.get_mut("models").and_then(Value::as_object_mut) {
        for model in models.values_mut() {
            not_null(model, "models", &["cache_read_price", "cache_write_price"])?;
            if let Some(profile) = model.get("routing_profile") {
                valid(
                    profile.is_object(),
                    "models.routing_profile must be an object",
                )?;
                let identity = json!([
                    model["provider"],
                    model["base_url"]
                        .as_str()
                        .unwrap_or_default()
                        .trim_end_matches('/'),
                    model["model"].as_str().unwrap_or_default().trim()
                ]);
                if profile["identity"] != identity {
                    model["routing_profile"] = json!({});
                } else {
                    not_null(
                        profile,
                        "models.routing_profile",
                        &[
                            "tools",
                            "picture",
                            "answer_failed",
                            "reply_ms",
                            "first_text_ms",
                            "cold_first_text_ms",
                            "warm_first_text_ms",
                        ],
                    )?;
                }
            }
        }
    }
    serde_path_to_error::deserialize(raw).map_err(diagnostic)
}

fn object(raw: &Value, key: &str, nullable: bool) -> Checked<()> {
    valid(
        raw.get(key)
            .is_none_or(|v| v.is_object() || nullable && v.is_null()),
        format!("'{key}' must be an object"),
    )
}
fn not_null(raw: &Value, group: &str, keys: &[&str]) -> Checked<()> {
    for key in keys {
        valid(
            !raw.get(key).is_some_and(Value::is_null),
            format!("{group}.{key} cannot be null"),
        )?;
    }
    Ok(())
}

// Serde type errors can contain the value itself. Return field names and expected
// shapes only. In particular never copy an offending credential or header value.
fn diagnostic(error: serde_path_to_error::Error<serde_json::Error>) -> String {
    let key = error.path().to_string();
    let loc = key.split('.').collect::<Vec<_>>();
    let msg = error.inner().to_string();
    if let Some(field) = msg
        .strip_prefix("unknown field `")
        .and_then(|s| s.split('`').next())
    {
        return match loc.as_slice() {
            ["tool_servers", name, ..] => {
                format!("tool server '{name}': unknown setting '{field}'")
            }
            [group, ..] if *group != field => format!("'{group}': unknown setting '{field}'"),
            _ => format!("unknown setting '{field}'"),
        };
    }
    match loc.as_slice() {
        ["tool_servers", name, "env", ..] => {
            format!("tool server '{name}': 'env' must map names to text values")
        }
        ["tool_servers", name, "enabled"] => {
            format!("tool server '{name}': 'enabled' must be true or false")
        }
        ["voice", "input_engine"] => "Choose a supported speech input.".into(),
        ["version"] => "version must be the integer 1 or 2".into(),
        _ => {
            for (field, expected) in [
                ("headers", "a mapping of header names to text"),
                ("env", "a mapping of names to text"),
                ("password", "text"),
                ("token", "text"),
                ("api_key", "text"),
            ] {
                if let Some(i) = loc.iter().position(|&v| v == field) {
                    return format!("{} must be {expected}", loc[..=i].join("."));
                }
            }
            let reason = match msg.rsplit_once(", expected ").map(|(_, s)| s) {
                Some("a string") => "must be text",
                Some("a boolean") => "must be true or false",
                Some("i64" | "u64") => "must be a whole number",
                Some("a sequence") => "must be a list",
                Some("a map") => "must be an object",
                _ => "has an invalid type or unsupported value",
            };
            format!("{key} {reason}")
        }
    }
}
