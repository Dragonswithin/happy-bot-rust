//! Load the legacy config without writing back normalized fields or exposing secrets.
mod appearance;
mod validation;
use crate::defaults;
use serde_json::{Map, Value, json};
use std::{fs, io, path::Path};

pub struct Settings {
    pub value: Value,
    pub error: String,
}
type Checked<T> = Result<T, String>;
fn object(v: &Value) -> Checked<&Map<String, Value>> {
    v.as_object()
        .ok_or_else(|| "settings must be an object".into())
}
fn fields(v: &mut Value) -> Checked<&mut Map<String, Value>> {
    v.as_object_mut()
        .ok_or_else(|| "settings must be an object".into())
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
fn valid(condition: bool, message: impl Into<String>) -> Checked<()> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}

/// Merge fixed settings groups by schema; empty objects are user-keyed maps.
fn overlay(base: &mut Value, raw: &Value, group: &str) -> Checked<()> {
    if let Some(map) = base.as_object_mut() {
        let entries = raw
            .as_object()
            .ok_or_else(|| format!("'{group}' must be an object"))?;
        if map.is_empty() {
            *base = raw.clone();
            return Ok(());
        }
        for (key, value) in entries {
            let scope = if group.is_empty() {
                String::new()
            } else if group.contains('\'') {
                format!("{group}: ")
            } else {
                format!("'{group}': ")
            };
            let field = map
                .get_mut(key)
                .ok_or_else(|| format!("{scope}unknown setting '{key}'"))?;
            if field.is_boolean() && !value.is_boolean() {
                return Err(format!("{scope}'{key}' must be true or false"));
            }
            overlay(field, value, key)?;
        }
    } else {
        valid(
            base.is_null() || std::mem::discriminant(base) == std::mem::discriminant(raw),
            format!("invalid value for '{group}'"),
        )?;
        *base = raw.clone();
    }
    Ok(())
}
fn normalize_map(raw: &mut Value, key: &str, schema: &Value) -> Checked<()> {
    let Some(entries) = raw.get_mut(key) else {
        return Ok(());
    };
    let entries = entries
        .as_object_mut()
        .ok_or_else(|| format!("'{key}' must be an object"))?;
    for (name, entry) in entries {
        let mut template = schema.clone();
        if key == "models" {
            for k in ["cache_read_price", "cache_write_price"] {
                if entry.get(k).is_some() {
                    template[k] = json!(0)
                }
            }
        }
        let kind = match key {
            "models" => "model",
            "tool_servers" => "tool server",
            "routines" => "routine",
            _ => "role",
        };
        overlay(&mut template, entry, &format!("{kind} '{name}'"))?;
        if key == "models" {
            valid(
                !text(&template["provider"]).is_empty(),
                format!("model '{name}': 'provider' is required"),
            )?;
            valid(
                ["http://", "https://"]
                    .iter()
                    .any(|s| text(&template["base_url"]).starts_with(s)),
                format!("model '{name}': 'base_url' must start with http:// or https://"),
            )?;
            template["base_url"] = json!(text(&template["base_url"]).trim_end_matches('/'));
            for k in ["model", "api_key", "routing_hint"] {
                template[k] = json!(text(&template[k]).trim())
            }
            valid(
                template["model"] != "",
                format!("model '{name}': 'model' is required"),
            )?;
            let identity = json!([
                template["provider"],
                template["base_url"],
                template["model"]
            ]);
            let p = &mut template["routing_profile"];
            if p["identity"] != identity {
                *p = json!({})
            } else {
                let mut profile = json!({"identity":identity,"reply_ms":0,"first_text_ms":0,"tools":"unknown","picture":"skip","answer_failed":false});
                for k in ["warm_first_text_ms", "cold_first_text_ms"] {
                    if p.get(k).is_some() {
                        profile[k] = 0.into()
                    }
                }
                overlay(&mut profile, p, "routing_profile")?;
                *p = profile;
            }
        } else if key == "tool_servers" {
            for k in ["command", "url", "description"] {
                template[k] = json!(text(&template[k]).trim())
            }
            valid(
                (template["command"] == "") != (template["url"] == ""),
                format!(
                    "tool server '{name}': 'command' is required (or give 'url' for an HTTP server, but not both)"
                ),
            )?;
        }
        *entry = template;
    }
    Ok(())
}
fn normalize(raw: Value, home: &Path) -> Checked<Value> {
    let mut raw = raw;
    let version = raw["version"].clone();
    valid(
        raw.get("version").is_none() || version == 1 || version == 2,
        "unsupported settings version",
    )?;
    let schema: Value =
        serde_json::from_str(include_str!("entry_defaults.json")).expect("entry defaults");
    let raw_map = fields(&mut raw)?;
    let order = raw_map.remove("model_order");
    if let Some(wiki) = raw_map.remove("wikipedia")
        && !raw_map.contains_key("library")
    {
        let mut lib = json!({});
        for (old, new) in [("folder", "folders"), ("book", "books")] {
            if !text(&wiki[old]).is_empty() {
                lib[new] = json!([wiki[old]])
            }
        }
        for k in ["server", "auto_update", "download_monthly"] {
            if let Some(v) = wiki.get(k) {
                lib[k] = v.clone()
            }
        }
        if lib.get("download_monthly").is_none() && lib["auto_update"] == true {
            lib["download_monthly"] = true.into()
        }
        raw_map.insert("library".into(), lib);
    }
    for key in ["tool_servers", "roles", "models", "routines"] {
        normalize_map(&mut raw, key, &schema[key])?
    }
    let mut legacy = json!({});
    if let Some(agent) = raw.get_mut("agent").and_then(Value::as_object_mut) {
        for k in ["quick_model", "fallback_model", "monthly_spend_cap"] {
            if let Some(v) = agent.remove(k) {
                legacy[k] = v
            }
        }
    }
    if let Some(ui) = raw.get_mut("ui").and_then(Value::as_object_mut) {
        for k in schema["retired_ui"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
        {
            ui.remove(k);
        }
    }
    let mut s = defaults();
    for k in ["models", "pictures", "archives"] {
        if raw["storage"].get(k).is_some() {
            s["storage"][k] = json!("")
        }
    }
    for group in ["storage", "pictures", "photos"] {
        if raw.get(group).is_some_and(Value::is_null) {
            raw[group] = json!({})
        }
    }
    overlay(&mut s, &raw, "")?;
    s["version"] = json!(2);
    let active = text(&s["active_model"]).to_owned();
    let models = object(&s["models"])?;
    valid(
        active.is_empty() || models.contains_key(&active),
        format!("'active_model': model '{active}' is not set up"),
    )?;
    let mut ordered = vec![];
    let chosen = order.as_ref().cloned().unwrap_or_else(|| {
        json!([
            text(&legacy["quick_model"]),
            active,
            text(&legacy["fallback_model"])
        ])
    });
    let input = chosen
        .as_array()
        .ok_or("'model_order' must be a list of model names")?;
    for name in std::iter::once(active.as_str())
        .chain(input.iter().filter_map(Value::as_str))
        .chain(models.keys().map(String::as_str))
    {
        if models.contains_key(name) && !ordered.iter().any(|n| n == name) {
            ordered.push(name.to_owned())
        }
    }
    valid(
        input.iter().all(Value::is_string),
        "'model_order' must be a list of model names",
    )?;
    if order.is_none() {
        for (name, m) in fields(&mut s["models"])? {
            if name == text(&legacy["quick_model"]) {
                m["hand_over_long"] = true.into()
            }
            if legacy["monthly_spend_cap"].as_f64().unwrap_or_default() > 0.
                && m["monthly_cap"].as_f64() == Some(0.)
                && ["input_price", "output_price"]
                    .iter()
                    .any(|k| m[k].as_f64().unwrap_or_default() > 0.)
            {
                m["monthly_cap"] = legacy["monthly_spend_cap"].clone()
            }
        }
    }
    let routers = object(&s["models"])?
        .values()
        .filter(|m| m["chat_router"] == true)
        .count();
    valid(routers <= 1, "Choose one chat router")?;
    if version == 1 && routers > 0 {
        s["auto_rank_models"] = true.into()
    }
    s["active_model"] = json!(ordered.first().map_or("", String::as_str));
    s["model_order"] = json!(ordered);
    valid(
        s["history_days"].as_u64().is_some_and(|d| d <= 3650),
        "'history_days' must be a whole number of days from 0 to 3650",
    )?;
    valid(
        matches!(
            text(&s["approval_policy"]),
            "danger" | "changes" | "everything"
        ),
        "'approval_policy' must be one of danger, changes, everything",
    )?;
    for (role, r) in object(&s["roles"])? {
        valid(
            matches!(role.as_str(), "file_search" | "web_search"),
            format!("unknown role '{role}' (known: file_search, web_search)"),
        )?;
        for k in ["server", "tool"] {
            valid(
                !text(&r[k]).is_empty(),
                format!("role '{role}': '{k}' is required"),
            )?
        }
        valid(
            s["tool_servers"].get(text(&r["server"])).is_some(),
            format!(
                "role '{role}': tool server '{}' is not set up",
                text(&r["server"])
            ),
        )?;
        valid(
            !text(&r["query_argument"]).is_empty(),
            format!("role '{role}': 'query_argument' must be a name"),
        )?;
    }
    if s["tool_servers"]
        .get(text(&s["library"]["server"]))
        .is_none()
    {
        s["library"]["server"] = json!("")
    }
    if ["books", "folders"]
        .iter()
        .any(|k| s["library"][k].as_array().is_none_or(Vec::is_empty))
    {
        s["library"]["auto_update"] = false.into()
    }
    for (name, path) in fields(&mut s["folders"])? {
        valid(
            matches!(
                name.as_str(),
                "Desktop" | "Documents" | "Downloads" | "Pictures" | "Music" | "Videos"
            ),
            format!("unknown folder '{name}'"),
        )?;
        let p = text(path);
        valid(
            p.starts_with(['~', '/']),
            format!("'folders': {name} must be an absolute path or start with ~"),
        )?;
        if p == "~" {
            *path = json!(home)
        } else if let Some(rest) = p.strip_prefix("~/") {
            *path = json!(home.join(rest))
        }
    }
    normalize_groups(&mut s, &raw, &schema)?;
    validation::check(&mut s, &schema, home)?;
    appearance::validate(&mut s["ui"], &schema)?;
    // The old daemon upgrades its own offline reader on startup. Expose the same
    // effective environment in memory while leaving the saved config intact.
    let reader = text(&s["library"]["server"]).to_owned();
    if let Some(server) = s["tool_servers"].get_mut(&reader) {
        let command = std::iter::once(text(&server["command"]))
            .chain(
                server["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
            .collect::<Vec<_>>()
            .join(" ");
        if command.contains("openzim-mcp") {
            let env = fields(&mut server["env"])?;
            env.entry("OPENZIM_MCP_RATE_LIMIT__REQUESTS_PER_SECOND")
                .or_insert(json!("200"));
            env.entry("OPENZIM_MCP_RATE_LIMIT__BURST_SIZE")
                .or_insert(json!("600"));
        }
    }
    Ok(s)
}
fn normalize_groups(s: &mut Value, raw: &Value, schema: &Value) -> Checked<()> {
    let ui = &mut s["ui"];
    valid(
        schema["styles"]
            .as_array()
            .unwrap()
            .contains(&ui["robot_style"]),
        "'ui': unknown robot style",
    )?;
    for (k, bounds) in object(&schema["ui_ranges"])? {
        let (low, high) = (bounds[0].as_i64().unwrap(), bounds[1].as_i64().unwrap());
        valid(
            ui[k].as_i64().is_some_and(|v| (low..=high).contains(&v)),
            format!("'ui': '{k}' must be a whole number from {low} to {high}"),
        )?;
    }
    let theme = if ui["robot_mascot"] == true {
        ui["robot_style"].clone()
    } else {
        json!("wand")
    };
    for (event, sound) in fields(&mut ui["event_sounds"])? {
        if raw["ui"]["event_sounds"][event].get("theme").is_none() {
            sound["theme"] = theme.clone()
        }
        if raw["ui"].get("robot_sounds").is_some() && raw["ui"].get("event_sounds").is_none() {
            sound["enabled"] = json!(event == "open" && raw["ui"]["robot_sounds"] == true)
        }
    }
    if raw["ui"]["robot_sounds"] == true
        && raw["ui"]["event_sounds"]["open"].get("enabled").is_none()
    {
        ui["event_sounds"]["open"]["enabled"] = true.into()
    }
    ui["robot_sounds"] = ui["event_sounds"]["open"]["enabled"].clone();
    let agent = &mut s["agent"];
    let default_text = defaults()["agent"]["instructions"].clone();
    let instructions = text(&agent["instructions"]).trim().to_owned();
    agent["instructions"] = json!(instructions);
    if raw["agent"].get("remembered_facts").is_none()
        && let Some(tail) = instructions.strip_prefix(&format!("{}\n", text(&default_text)))
        && tail
            .lines()
            .all(|l| l.trim().is_empty() || l.starts_with("- "))
    {
        agent["instructions"] = default_text;
        agent["remembered_facts"] = json!(
            tail.lines()
                .filter_map(|l| l.strip_prefix("- "))
                .collect::<Vec<_>>()
        );
    }
    for fact in agent["remembered_facts"].as_array_mut().unwrap() {
        let content = if fact.is_string() {
            text(fact)
        } else {
            text(&fact["text"])
        }
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
        valid(
            !content.is_empty() && content.chars().count() <= 500,
            "A remembered fact needs 1–500 characters.",
        )?;
        *fact = json!({"text":content,"prompt":fact.get("prompt").cloned().unwrap_or(json!("")),"local_only":fact.get("local_only").cloned().unwrap_or(json!(true))});
    }
    for v in fields(&mut s["voice"])?.values_mut() {
        if let Some(t) = v.as_str() {
            *v = json!(t.trim())
        }
    }
    s["voice"]["base_url"] = json!(text(&s["voice"]["base_url"]).trim_end_matches('/'));
    Ok(())
}
impl Settings {
    pub fn load(path: &Path, home: &Path) -> Self {
        let result = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("could not read {}: {e}", path.display()))
                .and_then(|v| normalize(v, home)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(defaults()),
            Err(e) => Err(format!("could not read {}: {e}", path.display())),
        };
        match result {
            Ok(value) => Self {
                value,
                error: String::new(),
            },
            Err(error) => Self {
                value: defaults(),
                error,
            },
        }
    }
    pub(super) fn redacted(&self) -> Value {
        let mut v = self.value.clone();
        for (group, key) in [
            ("voice", "api_key"),
            ("photos", "api_key"),
            ("pictures", "api_key"),
            ("home", "token"),
        ] {
            mask(&mut v[group], key)
        }
        for account in v["pim"].as_object_mut().unwrap().values_mut() {
            mask(account, "password")
        }
        for group in ["models", "tool_servers"] {
            for entry in v[group].as_object_mut().unwrap().values_mut() {
                if group == "models" {
                    mask(entry, "api_key")
                }
                for k in ["env", "headers"] {
                    if let Some(map) = entry.get_mut(k).and_then(Value::as_object_mut) {
                        for secret in map.values_mut() {
                            *secret = Value::Null
                        }
                    }
                }
            }
        }
        v
    }
}
fn mask(v: &mut Value, key: &str) {
    if v[key].as_str().is_some_and(|s| !s.is_empty()) {
        v[key] = Value::Null
    }
}
