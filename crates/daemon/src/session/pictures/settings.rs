//! The `pictures` settings section as the setup wizard changes it (reference
//! `pictures.py` `validate_pictures` and `picture_routes.py` `_trial`, `save`
//! and `show_start_button`).
//!
//! `validate` checks a whole section with the reference's messages, so the
//! wizard shows the same words; the core settings parser checks it again when
//! `Profile::change` saves it. `trial` lays the service fields of a request
//! over the saved section without saving: a null key reuses the saved key only
//! for the same origin, a missing address takes the service's default, and a
//! loopback address or ComfyUI/AUTOMATIC1111 counts as the user's own server.
//! `with_options` applies the options that change only themselves. `view` is
//! the section without its key, with this month's cost read from the spending
//! ledger. `show_start_button` keeps "Make a picture" on the start screen
//! exactly while picture making is on; it writes settings and blocks. The
//! rest is pure.
use super::{making, services};
use crate::session::{
    Session,
    api::{Fault, Result},
    network, store,
};
use happy_bot_core::schema::{Config, Pictures};
use serde_json::Value;

pub(super) const SERVICES: [&str; 6] = [
    "local",
    "openai",
    "google",
    "openrouter",
    "comfyui",
    "automatic1111",
];
pub(super) const SERVICE_FIELDS: [&str; 5] = ["service", "url", "api_key", "model", "own_server"];
const OPTIONS: [&str; 6] = [
    "price",
    "monthly_cap",
    "family_safe",
    "quality",
    "avoid_text",
    "detailed_prompts",
];
/// Show "Make a picture" on the start screen while picture making is on.
pub(super) fn show_start_button(s: &Session) -> Result<()> {
    let current = s.settings();
    let on = current.value.pictures.enabled;
    let listed = current
        .value
        .ui
        .start_screen
        .iter()
        .any(|b| b == "pictures");
    if on == listed {
        return Ok(());
    }
    s.profile().change(|doc| {
        let buttons = &mut doc["ui"]["start_screen"];
        let mut list: Vec<Value> = buttons.as_array().cloned().unwrap_or_default();
        if on {
            list.push("pictures".into());
        } else {
            list.retain(|b| b != "pictures");
        }
        *buttons = list.into();
        Ok(())
    })?;
    Ok(())
}
/// The reference `validate_pictures`: the section normalized, or its message.
pub(super) fn validate(raw: &Value) -> Result<Pictures> {
    let given = raw
        .as_object()
        .ok_or_else(|| Fault::invalid("pictures must be an object"))?;
    let mut value = serde_json::to_value(Pictures::default()).map_err(|_| store::storage())?;
    value["api_key"] = "".into();
    let known: Vec<String> = value
        .as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    if let Some(unknown) = given.keys().filter(|k| !known.contains(k)).min() {
        return Err(Fault::invalid(format!(
            "pictures: unknown setting '{unknown}'"
        )));
    }
    for (k, v) in given {
        value[k] = v.clone();
    }
    if ![
        "enabled",
        "own_server",
        "family_safe",
        "avoid_text",
        "detailed_prompts",
    ]
    .iter()
    .all(|k| value[k].is_boolean())
    {
        return Err(Fault::invalid(
            "pictures.enabled, own_server, family_safe, avoid_text and detailed_prompts must be true or false",
        ));
    }
    if !matches!(value["quality"].as_str(), Some("standard" | "higher")) {
        return Err(Fault::invalid(
            r#"pictures.quality must be "standard" or "higher""#,
        ));
    }
    if !value["service"]
        .as_str()
        .is_some_and(|s| SERVICES.contains(&s))
    {
        return Err(Fault::invalid(format!(
            "pictures.service must be one of {}",
            SERVICES.join(", ")
        )));
    }
    let url = value["url"]
        .as_str()
        .filter(|u| u.is_empty() || network::endpoint(u.trim_end_matches('/')).is_ok())
        .ok_or_else(|| Fault::invalid("pictures.url must be an http:// or https:// address"))?
        .trim_end_matches('/')
        .to_owned();
    for k in ["api_key", "model"] {
        if !value[k].as_str().is_some_and(|s| s.chars().count() <= 512) {
            return Err(Fault::invalid(format!("pictures.{k} must be text")));
        }
    }
    for k in ["price", "monthly_cap"] {
        if !value[k].as_f64().is_some_and(|n| n >= 0. && n.is_finite()) {
            return Err(Fault::invalid(format!(
                "pictures.{k} must be a number of at least 0"
            )));
        }
    }
    if value["enabled"] == true && url.is_empty() {
        return Err(Fault::invalid(
            "pictures: an address is needed to turn picture making on",
        ));
    }
    value["url"] = url.into();
    for k in ["api_key", "model"] {
        value[k] = value[k].as_str().unwrap_or_default().trim().into();
    }
    for k in ["price", "monthly_cap"] {
        value[k] = value[k].as_f64().unwrap_or_default().into();
    }
    serde_json::from_value(value).map_err(|_| Fault::invalid("pictures must be an object"))
}
fn same_origin(a: &str, b: &str) -> bool {
    match (network::endpoint(a), network::endpoint(b)) {
        (Ok(a), Ok(b)) => a.origin() == b.origin(),
        _ => false,
    }
}
/// The service in `body` laid over the saved settings, turned on.
pub(super) fn trial(saved: &Pictures, body: &Value) -> Result<Pictures> {
    let mut value = serde_json::to_value(saved).map_err(|_| store::storage())?;
    value["api_key"] = saved.api_key.clone().into();
    // Test pictures can be billed before the form is saved.
    for k in SERVICE_FIELDS.into_iter().chain(["price", "monthly_cap"]) {
        if let Some(v) = body.get(k) {
            value[k] = v.clone();
        }
    }
    let service = value["service"].as_str().unwrap_or_default().to_owned();
    let default = services::default(&services::DEFAULT_URLS, &service);
    if !default.is_empty() && value["url"].as_str().is_none_or(str::is_empty) {
        value["url"] = default.into();
    }
    let url = value["url"].as_str().unwrap_or_default().to_owned();
    if body.get("api_key").is_some_and(Value::is_null) {
        value["api_key"] = if same_origin(&url, &saved.url) {
            saved.api_key.clone()
        } else {
            String::new()
        }
        .into();
    }
    if service != "local" && body.get("own_server").is_none() {
        value["own_server"] = (matches!(service.as_str(), "comfyui" | "automatic1111")
            || happy_bot_core::loopback(&url))
        .into();
    }
    value["enabled"] = true.into();
    validate(&value)
}
pub(super) fn view(c: &Config) -> Value {
    let p = &c.pictures;
    let mut v = serde_json::to_value(p).unwrap_or_default();
    if let Some(map) = v.as_object_mut() {
        map.remove("api_key");
    }
    v["has_key"] = (!p.api_key.is_empty()).into();
    v["spent"] = if p.enabled {
        making::month_cost(p)
    } else {
        Some(0.)
    }
    .into();
    v
}
/// The saved section with the options in `body` that change only themselves.
pub(super) fn with_options(base: &Pictures, body: &Value) -> Result<Pictures> {
    let mut value = stored(base)?;
    for k in OPTIONS {
        if let Some(v) = body.get(k) {
            value[k] = v.clone();
        }
    }
    validate(&value)
}
/// The section as it is written to the settings, key included.
pub(super) fn stored(p: &Pictures) -> Result<Value> {
    let mut value = serde_json::to_value(p).map_err(|_| store::storage())?;
    value["api_key"] = p.api_key.clone().into();
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn validation_uses_the_reference_messages() {
        let ok = validate(&json!({"service":"openai","url":"http://127.0.0.1:1234/","api_key":" k ","enabled":true})).unwrap();
        assert_eq!(ok.url, "http://127.0.0.1:1234");
        assert_eq!(ok.api_key, "k");
        for (bad, message) in [
            (
                json!({"colour":"red"}),
                "pictures: unknown setting 'colour'",
            ),
            (
                json!({"quality":"best"}),
                r#"pictures.quality must be "standard" or "higher""#,
            ),
            (
                json!({"service":"dalle"}),
                "pictures.service must be one of local, openai, google, openrouter, comfyui, automatic1111",
            ),
            (
                json!({"url":"ftp://x"}),
                "pictures.url must be an http:// or https:// address",
            ),
            (
                json!({"price":-1}),
                "pictures.price must be a number of at least 0",
            ),
            (
                json!({"monthly_cap":true}),
                "pictures.monthly_cap must be a number of at least 0",
            ),
            (
                json!({"enabled":true}),
                "pictures: an address is needed to turn picture making on",
            ),
            (
                json!({"family_safe":"yes"}),
                "pictures.enabled, own_server, family_safe, avoid_text and detailed_prompts must be true or false",
            ),
        ] {
            assert_eq!(validate(&bad).err().unwrap().message, message);
        }
    }
    #[test]
    fn a_trial_keeps_the_saved_key_only_for_the_same_origin() {
        let saved = Pictures {
            service: "openai".into(),
            url: "https://api.openai.com".into(),
            api_key: "secret".into(),
            own_server: false,
            ..Default::default()
        };
        let same = trial(&saved, &json!({"service":"openai","url":"","api_key":null})).unwrap();
        assert_eq!(same.api_key, "secret");
        assert_eq!(same.url, "https://api.openai.com");
        assert!(!same.own_server);
        let moved = trial(&saved, &json!({"url":"http://127.0.0.1:9/","api_key":null})).unwrap();
        assert_eq!(moved.api_key, "");
        assert!(moved.own_server, "a loopback address is the user's own");
        let comfy = trial(
            &saved,
            &json!({"service":"comfyui","url":"http://192.168.1.20:8188"}),
        )
        .unwrap();
        assert!(comfy.own_server && comfy.enabled);
    }
}
