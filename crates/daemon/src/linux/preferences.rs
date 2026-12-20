//! Commit complete, validated snapshots. Incoming nulls are placeholders from
//! the redacted UI, never permission to move a secret to a different service.
//! Reconcile services after releasing writer and archive locks.
mod runtime;
use super::{
    Session,
    api::{Fault, Input, Result},
    store,
};
use happy_bot_core::{Settings, schema::Config};
use happy_bot_platform as platform;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
};

const LIMIT: u64 = 8 * 1024 * 1024;

pub(super) enum Update {
    Settings(Input),
    Import(Value),
}

pub(super) struct Profile {
    path: PathBuf,
    current: RwLock<Arc<Settings>>,
    revision: Mutex<Option<String>>,
    runtime: runtime::Runtime,
}
impl Profile {
    pub fn load(path: &Path, home: &Path) -> std::result::Result<Self, String> {
        let bytes =
            store::bytes(path, LIMIT).map_err(|e| format!("could not read config.json: {e}"))?;
        let current = match &bytes {
            Some(b) => Settings::parse(b, home)?,
            None => Settings::load(path, home)?,
        };
        let current = Arc::new(current);
        Ok(Self {
            path: path.into(),
            runtime: runtime::Runtime::new(current.clone()),
            current: RwLock::new(current),
            revision: Mutex::new(bytes.as_deref().map(store::hash)),
        })
    }
    pub fn read(&self) -> Arc<Settings> {
        self.current
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    pub fn change(&self, edit: impl FnOnce(&mut Value) -> Result<()>) -> Result<Arc<Settings>> {
        let mut revision = self.revision.lock().map_err(|_| store::storage())?;
        let old = self.read();
        let mut doc = json!(old.value);
        edit(&mut doc)?;
        restore(&mut doc, &old.value);
        let checked = Arc::new(
            Settings::parse(
                &serde_json::to_vec(&doc).map_err(|_| store::storage())?,
                &platform::home(),
            )
            .map_err(Fault::invalid)?,
        );
        let next = private_snapshot(&checked.value);
        let bytes = serde_json::to_vec_pretty(&next).map_err(|_| store::storage())?;
        if bytes.len() > LIMIT as usize {
            return Err(Fault::invalid("Settings exceed the 8 MiB limit."));
        }
        // Round-trip canonical data before replacing an older profile.
        Settings::parse(&bytes, &platform::home()).map_err(Fault::invalid)?;
        let before = store::bytes(&self.path, LIMIT).map_err(|_| store::storage())?;
        if before.as_deref().map(store::hash) != *revision {
            return Err(Fault::new(
                "conflict",
                "Settings changed outside Happy Bot. Restart the session before saving.",
            ));
        }
        if let Some(data) = before
            && serde_json::from_slice::<Value>(&data)
                .ok()
                .is_some_and(|v| v["version"] != 2)
        {
            let backup = self
                .path
                .with_file_name(format!("config-before-v2-{}.json", store::hash(&data)));
            if !backup.try_exists().map_err(|_| store::storage())? {
                store::replace(&backup, &data)?
            }
        }
        store::replace(&self.path, &bytes)?;
        *revision = Some(store::hash(&bytes));
        *self.current.write().unwrap_or_else(|e| e.into_inner()) = checked.clone();
        Ok(checked)
    }
}
impl Session {
    pub(super) fn profile(&self) -> &Profile {
        self.settings.as_ref().expect("validated by the dispatcher")
    }
    pub(super) fn settings(&self) -> Arc<Settings> {
        self.profile().read()
    }
}
pub(super) fn private_snapshot(config: &Config) -> Value {
    let mut value = json!(config);
    for (key, model) in &config.models {
        value["models"][key]["api_key"] = json!(model.api_key);
        value["models"][key]["headers"] = json!(model.headers);
    }
    for (key, server) in &config.tool_servers {
        value["tool_servers"][key]["env"] = json!(server.env);
        value["tool_servers"][key]["headers"] = json!(server.headers);
    }
    value["voice"]["api_key"] = json!(config.voice.api_key);
    value["pictures"]["api_key"] = json!(config.pictures.api_key);
    value["photos"]["api_key"] = json!(config.photos.api_key);
    value["pim"]["dav"]["password"] = json!(config.pim.dav.password);
    value["pim"]["mail"]["password"] = json!(config.pim.mail.password);
    value["home"]["token"] = json!(config.home.token);
    value
}

fn same_origin(a: &Value, b: &Value) -> bool {
    let origin = |v: &Value| {
        let url = url::Url::parse(v.as_str()?).ok()?;
        (matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none())
        .then(|| url.origin())
    };
    origin(a).is_some_and(|first| Some(first) == origin(b))
}
fn inherit(new: &mut Value, old: &Value, key: &str, matched: bool) {
    if new.get(key).is_some_and(Value::is_null) {
        new[key] = if matched && old[key].is_string() {
            old[key].clone()
        } else {
            json!("")
        };
    }
}
fn restore(new: &mut Value, config: &Config) {
    let old = private_snapshot(config);
    for (name, field) in [
        ("voice", "api_key"),
        ("pictures", "api_key"),
        ("photos", "api_key"),
        ("home", "token"),
    ] {
        let previous = &old[name];
        let Some(current) = new.get_mut(name) else {
            continue;
        };
        let same = if name == "voice" {
            current["base_url"] == previous["base_url"]
        } else {
            (same_origin(&current["url"], &previous["url"]) || current["url"] == previous["url"])
                && (name != "pictures" || current["service"] == previous["service"])
        };
        inherit(current, previous, field, same);
    }
    for (name, fields) in [
        ("dav", &["url", "user", "certificate"][..]),
        (
            "mail",
            &[
                "user",
                "imap_host",
                "imap_port",
                "imap_security",
                "smtp_host",
                "smtp_port",
                "smtp_security",
            ][..],
        ),
    ] {
        let previous = &old["pim"][name];
        if let Some(current) = new.get_mut("pim").and_then(|pim| pim.get_mut(name)) {
            let same = fields.iter().all(|&k| current[k] == previous[k]);
            inherit(current, previous, "password", same);
        }
    }
    for group in ["models", "tool_servers"] {
        let Some(entries) = new.get_mut(group).and_then(Value::as_object_mut) else {
            continue;
        };
        for (name, current) in entries {
            let previous = &old[group][name];
            let matched = if group == "models" {
                same_origin(&current["base_url"], &previous["base_url"])
            } else if current["url"].as_str().is_some_and(|url| !url.is_empty()) {
                same_origin(&current["url"], &previous["url"])
            } else {
                current["command"]
                    .as_str()
                    .is_some_and(|command| !command.is_empty())
                    && current["command"] == previous["command"]
                    && current["args"] == previous["args"]
                    && current["env"].as_object().is_some_and(|env| {
                        previous["env"].as_object().is_some_and(|prev| {
                            env.len() == prev.len()
                                && env.iter().all(|(k, v)| {
                                    prev.get(k).is_some_and(|s| v.is_null() || v == s)
                                })
                        })
                    })
            };
            if group == "models" {
                inherit(current, previous, "api_key", matched);
            }
            for field in ["env", "headers"] {
                if let Some(map) = current.get_mut(field).and_then(Value::as_object_mut) {
                    map.retain(|k, v| {
                        if !v.is_null() {
                            return true;
                        }
                        if matched && previous[field][k].is_string() {
                            *v = previous[field][k].clone();
                            true
                        } else {
                            false
                        }
                    });
                }
            }
        }
    }
}
pub(super) fn edit_fact(agent: &mut Value, body: &Value) -> Result<()> {
    let action = body["action"].as_str().unwrap_or("");
    let mut fact = body["fact"].as_str().unwrap_or_default().trim().to_string();
    if action == "move" {
        let old = body["old"].as_str().unwrap_or_default();
        let instructions = agent["instructions"].as_str().unwrap_or_default();
        if !old.starts_with("- ") || instructions.lines().filter(|s| *s == old).count() != 1 {
            return Err(Fault::invalid(
                "That instruction changed. Reload and select it again.",
            ));
        }
        agent["instructions"] = json!(
            instructions
                .lines()
                .filter(|s| *s != old)
                .collect::<Vec<_>>()
                .join("\n")
        );
        fact = old[2..].trim().into();
    }
    if agent.get("remembered_facts").is_none() {
        agent["remembered_facts"] = json!([])
    }
    let facts = agent["remembered_facts"]
        .as_array_mut()
        .ok_or_else(store::storage)?;
    let mut record = json!({"text":fact,"local_only":body.get("local_only").cloned().unwrap_or(json!(true)),"prompt":body.get("prompt").cloned().unwrap_or(json!(""))});
    match action {
        "move" | "add" => facts.push(record),
        "edit" | "delete" => {
            let old = &body["old"];
            let index = facts
                .iter()
                .position(|v| {
                    v == old || (old.is_string() && v["text"] == *old && v["prompt"] == "")
                })
                .ok_or_else(|| Fault::invalid("That fact changed. Reload and try again."))?;
            if action == "delete" {
                facts.remove(index);
            } else {
                record["prompt"] = facts[index]["prompt"].clone();
                if body.get("local_only").is_none() {
                    record["local_only"] = facts[index]["local_only"].clone();
                }
                facts[index] = record;
            }
        }
        _ => return Err(Fault::invalid("Choose a remembered-fact action.")),
    }
    Ok(())
}
/// A revision of the redacted fields covered by PUT. Facts are edited via
/// /memory. Excluding them lets a memory edit commute with a page save.
fn revision(doc: &Value) -> String {
    let mut view = doc.clone();
    // A missing profile has no model order until the first write.
    if view["model_order"].is_null() {
        view["model_order"] = json!([]);
    }
    if let Some(agent) = view["agent"].as_object_mut() {
        agent.remove("remembered_facts");
    }
    store::hash(view.to_string().as_bytes())
}

/// Only the HTTP view carries the revision. On disk and in backups the
/// settings schema stays compatible with the original app.
pub(super) fn versioned(mut reply: Value) -> Value {
    reply["settings"]["_revision"] = revision(&reply["settings"]).into();
    reply
}

// A QML round trip can turn a stored threshold of 80.0 into 80. Compare
// numbers by value, while still distinguishing a missing field from null.
fn same_sensor_rule(saved: &Value, expected: &Value) -> bool {
    match (saved.as_object(), expected.as_object()) {
        (Some(a), Some(b)) => {
            a.len() == b.len()
                && a.iter().all(|(key, value)| {
                    b.get(key).is_some_and(|other| {
                        value == other || value.is_number() && value.as_f64() == other.as_f64()
                    })
                })
        }
        _ => saved == expected,
    }
}

fn change_ui(ui: &mut Value, body: &Value) -> Result<()> {
    let changes = body["changes"]
        .as_object()
        .ok_or_else(|| Fault::invalid("changes must be an object"))?;
    for (key, value) in changes {
        if key != "sensor_rules" {
            ui[key] = value.clone();
            continue;
        }
        // /ui patches individual channels. A null entry restores that
        // channel's defaults. A full settings import still replaces the map.
        let edits = value
            .as_object()
            .ok_or_else(|| Fault::invalid("Sensor settings must be an object"))?;
        let rules = ui[key].as_object_mut().ok_or_else(store::storage)?;
        for (id, rule) in edits {
            // Compare under the same lock as the write. Older clients send
            // no precondition. The app and panel can edit different rows.
            if let Some(expected) = body.get("expected_sensor_rules")
                && !expected.get(id).is_some_and(|prior| {
                    same_sensor_rule(rules.get(id).unwrap_or(&Value::Null), prior)
                })
            {
                return Err(Fault::new(
                    "stale",
                    "This sensor changed in another window. Check its limits and try again.",
                ));
            }
            if rule.is_null() {
                rules.remove(id);
            } else {
                rules.insert(id.clone(), rule.clone());
            }
        }
    }
    Ok(())
}

pub(super) fn route(session: &Session, r: &Input) -> Result {
    if r.method == axum::http::Method::GET {
        return Ok(json!({"ok":true,"facts":session.settings().value.agent.remembered_facts}));
    }
    let saved = session.profile().change(|v| {
        match r.path.as_str() {
            "/ui" => change_ui(&mut v["ui"], &r.body)?,
            "/memory" => edit_fact(&mut v["agent"], &r.body)?,
            _ => {
                let mut incoming = r.body["settings"].clone();
                let fields = incoming
                    .as_object_mut()
                    .ok_or_else(|| Fault::invalid("settings must be an object"))?;
                // Older clients construct full settings without a revision.
                // Compare versioned requests under the same lock as commit.
                if let Some(expected) = fields.remove("_revision")
                    && expected != revision(v)
                {
                    return Err(Fault::new(
                        "stale",
                        "Settings changed in another window. Reload and try again.",
                    ));
                }
                let agent = fields.entry("agent").or_insert_with(|| json!({}));
                // Memory has its own compare-and-edit API. Take the live
                // value under the writer lock, including an empty list after
                // the last fact is deleted. Import deliberately replaces it.
                if agent.is_object() {
                    agent["remembered_facts"] = v["agent"]["remembered_facts"].clone();
                }
                *v = incoming;
            }
        }
        Ok(())
    })?;
    Ok(if r.path == "/ui" {
        json!({"ok":true,"ui":saved.value.ui})
    } else {
        versioned(json!({"ok":true,"settings":saved.value}))
    })
}
