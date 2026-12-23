//! The user's Home Assistant: the `/home` setup routes and the `home_*`
//! assistant tools (reference `home_routes.py` and `tools/home.py`).
//!
//! Routes, for the setup page `HomeSetup.qml`:
//! - `GET /home`: the address, `has_token` (never the token), `ready`,
//!   whether Home Assistant's own MCP server is added (`mcp`) and Happy
//!   Bot's own Home Assistant (`own`, with its setup `job`).
//! - `POST /home` `{url, token, mcp}`: check, then save `settings.home`. A
//!   missing or null token keeps the saved one for the same address. With
//!   `mcp` the tool server `home-assistant` is added on demand with approval
//!   for every call; without it only that entry Happy Bot added is removed.
//! - `POST /home/remove`, `POST /home/setup {password}` (background job
//!   `home`), `POST /home/own/remove {delete_data}`.
//!
//! Plain http to an internet address is refused, because the token would
//! travel readable. Errors are `400 {"ok":false,"error"}` like the reference.
//!
//! Tools are offered once an address and token are saved. Home Assistant is
//! the user's own server, so the tools stay available under Local Only, as
//! in the reference. `home_control` is `danger` (approval every time) for
//! locks, alarm panels, garage doors, gates and doors, or more than `MANY`
//! devices at once (`danger`).
mod client;
#[cfg(test)]
mod fake;
#[cfg(target_os = "linux")]
mod setup;
mod socket;

#[cfg(windows)]
use super::absent::home_setup as setup;
use super::{
    Session,
    api::{Fault, Input, Result},
    network,
};
use client::{Client, Entity};
use happy_bot_core::schema::Config;
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) const NAMES: &[&str] = &["home_devices", "home_state", "home_control"];
const MCP_SERVER: &str = "home-assistant";
const MCP_DESCRIPTION: &str = "Home Assistant's own tools (each use asks first)";
const MANY: usize = 10;
const MAX_LISTED: usize = 80;
const MAX_TILES: usize = 500;
const LISTED: [&str; 11] = [
    "light",
    "switch",
    "fan",
    "climate",
    "cover",
    "lock",
    "scene",
    "media_player",
    "alarm_control_panel",
    "sensor",
    "binary_sensor",
];
const ACTIONS: [&str; 13] = [
    "on",
    "off",
    "toggle",
    "brightness",
    "temperature",
    "open",
    "close",
    "stop",
    "lock",
    "unlock",
    "scene",
    "play",
    "pause",
];

fn ready(c: &Config) -> bool {
    !c.home.url.is_empty() && !c.home.token.is_empty()
}
pub(super) fn offered(c: &Config, name: &str) -> bool {
    NAMES.contains(&name) && ready(c)
}
fn ours(server: &Value) -> bool {
    server["description"] == MCP_DESCRIPTION
        && server["url"]
            .as_str()
            .is_some_and(|u| u.ends_with("/api/mcp"))
}
fn job(s: &Session) -> Value {
    let mut status = s.jobs.status("home");
    for key in ["step", "error"] {
        if !status[key].is_string() {
            status[key] = "".into();
        }
    }
    status
}
fn view(s: &Session, name: &str) -> Value {
    let settings = s.settings();
    let c = &settings.value;
    let own = setup::state();
    let set_up = setup::port(&own).is_some();
    let own_url = if set_up {
        setup::url(&own)
    } else {
        String::new()
    };
    let mcp = c
        .tool_servers
        .get(MCP_SERVER)
        .is_some_and(|server| ours(&json!(server)));
    json!({"ok":true,"url":c.home.url,"has_token":!c.home.token.is_empty(),"ready":ready(c),
        "name":name,"mcp":mcp,"own":{"set_up":set_up,"in_use":set_up && c.home.url==own_url,
        "user":own["user"].as_str().unwrap_or(""),"url":own_url,"job":job(s)}})
}
fn bad(message: impl Into<String>) -> Fault {
    Fault::invalid(message)
}
fn forget(s: &Session) -> Result<()> {
    s.profile().change(|v| {
        v["home"] = json!({"url":"","token":""});
        if let Some(servers) = v["tool_servers"].as_object_mut()
            && servers.get(MCP_SERVER).is_some_and(ours)
        {
            servers.remove(MCP_SERVER);
        }
        Ok(())
    })?;
    Ok(())
}
async fn connect(s: &Session, r: &Input) -> Result {
    let settings = s.settings();
    let saved = &settings.value.home;
    let url = r.arg("url").trim().trim_end_matches('/').to_owned();
    if !url.is_empty() {
        let parsed = url::Url::parse(&url).ok();
        if !parsed.is_some_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host()) {
            return Err(bad(
                "home.url must be Home Assistant's address, such as http://homeassistant.local:8123",
            ));
        }
    }
    let token = match r.body["token"].as_str().map(str::trim) {
        Some(t) if !t.is_empty() => t.to_owned(),
        _ if url == saved.url => saved.token.clone(),
        _ => String::new(),
    };
    if url.is_empty() || token.is_empty() {
        return Err(bad(
            "Give Home Assistant's address and a long-lived access token.",
        ));
    }
    if network::plain_internet(&url).await {
        return Err(bad(
            "That address is plain http over the internet; use https so the token stays private.",
        ));
    }
    let found = Client::new(&url, &token)
        .check()
        .await
        .map_err(|e| bad(e.message))?;
    let wants = r.body["mcp"] == true;
    s.profile()
        .change(|v| {
            v["home"] = json!({"url":url,"token":token});
            if !v["tool_servers"].is_object() {
                v["tool_servers"] = json!({});
            }
            let servers = v["tool_servers"].as_object_mut().unwrap();
            let existing = servers.get(MCP_SERVER).cloned();
            if wants && existing.as_ref().is_none_or(ours) {
                servers.insert(MCP_SERVER.into(), json!({"command":"","args":[],"env":{},"enabled":true,"read_only":false,"tools":null,"url":format!("{url}/api/mcp"),"headers":{"Authorization":format!("Bearer {token}")},"on_demand":true,"approve_each_call":true,"description":MCP_DESCRIPTION}));
            } else if !wants && existing.as_ref().is_some_and(ours) {
                servers.remove(MCP_SERVER);
            }
            Ok(())
        })
        .map_err(|e| bad(e.message))?;
    Ok(view(s, found["name"].as_str().unwrap_or("Home")))
}
fn start_own(s: Arc<Session>, r: &Input) -> Result {
    let settings = s.settings();
    let own = setup::state();
    let url = &settings.value.home.url;
    if !url.is_empty() && !(setup::port(&own).is_some() && *url == setup::url(&own)) {
        return Err(bad("Disconnect your current Home Assistant first."));
    }
    let password = r.arg("password").to_owned();
    if password.chars().count() < setup::MIN_PASSWORD {
        return Err(bad(format!(
            "Choose a password of at least {} characters for Home Assistant.",
            setup::MIN_PASSWORD
        )));
    }
    let work = s
        .jobs
        .start("home", &[], json!({"step":"","error":""}))
        .map_err(|_| bad("Home Assistant is already being set up."))?;
    let session = s.clone();
    tokio::spawn(async move {
        let probe = work.probe();
        let result = setup::set_up(password, |step| probe.update(json!({"step":step})))
            .await
            .and_then(|home| {
                session.profile().change(|v| {
                    v["home"] = home.clone();
                    Ok(())
                })?;
                Ok(json!({"step":"","error":""}))
            });
        work.finish(result);
    });
    Ok(view(&s, ""))
}
/// `POST /services/homeassistant {action, delete_data}` for the CLI's
/// `happy-bot homeassistant status|update|remove` (reference `cli.py`). Like
/// the reference command, removal leaves the saved connection alone.
pub(super) async fn command(r: &Input) -> Result {
    let text = match r.arg("action") {
        "status" => return Ok(json!({"ok":true,"status":setup::status().await})),
        "update" => setup::update().await?,
        "remove" => {
            let delete = r.flag("delete_data");
            setup::remove(delete).await?;
            if delete {
                "Happy Bot's Home Assistant was removed.".into()
            } else {
                format!(
                    "Happy Bot's Home Assistant was removed. Its home is kept in {}; remove again with --delete-data to delete it.",
                    setup::folder().display()
                )
            }
        }
        _ => return Err(Fault::invalid("Choose status, update or remove.")),
    };
    Ok(json!({"ok":true,"message":text}))
}
/// `GET /home`, `POST /home`, `/home/remove`, `/home/setup` and
/// `/home/own/remove`.
pub(super) async fn route(s: Arc<Session>, r: &Input) -> Result {
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", _) => Ok(view(&s, "")),
        (_, "/home") => connect(&s, r).await,
        (_, "/home/remove") => {
            forget(&s).map_err(|e| bad(e.message))?;
            Ok(view(&s, ""))
        }
        (_, "/home/setup") => start_own(s, r),
        _ => {
            let own = setup::state();
            let in_use =
                setup::port(&own).is_some() && s.settings().value.home.url == setup::url(&own);
            setup::remove(r.flag("delete_data"))
                .await
                .map_err(|e| bad(e.message))?;
            if in_use {
                forget(&s).map_err(|e| bad(e.message))?;
            }
            Ok(view(&s, ""))
        }
    }
}

fn client(c: &Config) -> Client {
    Client::new(&c.home.url, &c.home.token)
}
async fn named(c: &Config, words: &str) -> Result<Vec<Entity>> {
    if words.trim().is_empty() {
        return Err(Fault::invalid(
            "'name' is required: the device or room, such as 'living room lights'",
        ));
    }
    let found = client::find(&client(c).entities().await?, words);
    if found.is_empty() {
        return Err(Fault::invalid(format!(
            "nothing in Home Assistant matches '{words}'; use home_devices to see the names"
        )));
    }
    Ok(found)
}
fn action(a: &Value) -> Result<String> {
    let action = a["action"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !ACTIONS.contains(&action.as_str()) {
        return Err(Fault::invalid(format!(
            "'action' must be one of {}",
            ACTIONS.join(", ")
        )));
    }
    Ok(action)
}
fn number(v: &Value, low: f64, high: f64) -> Result<f64> {
    let n = v
        .as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .ok_or_else(|| Fault::invalid("'value' must be a number"))?;
    if !(low..=high).contains(&n) {
        return Err(Fault::invalid(format!(
            "'value' must be from {low} to {high}"
        )));
    }
    Ok(n)
}
/// `(domain, service, extra data)` for doing `action` to `e`.
fn service(e: &Entity, action: &str, value: &Value) -> Result<(String, String, Value)> {
    let domain = e.domain();
    let cannot = || Fault::invalid(format!("{} ({domain}) cannot {action}", e.name));
    let out = |d: &str, s: &str, data: Value| Ok((d.to_owned(), s.to_owned(), data));
    match action {
        "on" | "off" | "toggle" => {
            if matches!(
                domain,
                "sensor" | "binary_sensor" | "lock" | "alarm_control_panel"
            ) {
                return Err(Fault::invalid(format!(
                    "{} cannot be turned {action}",
                    e.name
                )));
            }
            match domain {
                "cover" => out(
                    "cover",
                    match action {
                        "on" => "open_cover",
                        "off" => "close_cover",
                        _ => "toggle",
                    },
                    json!({}),
                ),
                "scene" => out("scene", "turn_on", json!({})),
                d => out(
                    d,
                    match action {
                        "on" => "turn_on",
                        "off" => "turn_off",
                        _ => "toggle",
                    },
                    json!({}),
                ),
            }
        }
        "brightness" if domain == "light" => out(
            "light",
            "turn_on",
            json!({"brightness_pct":number(value, 0.0, 100.0)?}),
        ),
        "temperature" if domain == "climate" => out(
            "climate",
            "set_temperature",
            json!({"temperature":number(value, -50.0, 100.0)?}),
        ),
        "open" | "close" | "stop" if domain == "cover" => {
            out("cover", &format!("{action}_cover"), json!({}))
        }
        "lock" | "unlock" if domain == "lock" => out("lock", action, json!({})),
        "scene" if domain == "scene" => out("scene", "turn_on", json!({})),
        "play" | "pause" if domain == "media_player" => {
            out("media_player", &format!("media_{action}"), json!({}))
        }
        _ => Err(cannot()),
    }
}
/// Whether `home_control` must always ask: security devices, or more than
/// `MANY` at once. A call that cannot resolve its devices changes nothing,
/// so it stays `change` and reports its own problem.
pub(super) async fn danger(c: &Config, name: &str, a: &Value) -> bool {
    if name != "home_control" || action(a).is_err() {
        return false;
    }
    match named(c, a["name"].as_str().unwrap_or_default()).await {
        Ok(found) => found.len() > MANY || found.iter().any(client::is_security),
        Err(_) => false,
    }
}
fn worth_listing(e: &Entity) -> bool {
    LISTED.contains(&e.domain())
        && (e.domain() != "sensor"
            || matches!(
                e.attributes.get("device_class").and_then(Value::as_str),
                Some("temperature" | "humidity")
            ))
}
/// The devices worth a tile, as values: name, room, state and what each can do.
pub(super) async fn tiles(c: &Config) -> Result<Vec<Value>> {
    let mut all: Vec<Entity> = client(c)
        .entities()
        .await?
        .into_iter()
        .filter(worth_listing)
        .collect();
    all.sort_by_key(|e| (e.area.is_empty(), e.area.clone(), e.name.to_lowercase()));
    Ok(all
        .iter()
        .take(MAX_TILES)
        .map(|e| {
            let of = |key: &str| e.attributes.get(key).cloned().unwrap_or_default();
            let brightness = of("brightness").as_f64().map(|b| (b / 2.55).round());
            json!({"id":e.id,"name":e.name,"room":e.area,"kind":e.domain(),"state":e.state,
                "unit":of("unit_of_measurement"),"class":of("device_class"),"brightness":brightness,
                "temperature":of("temperature"),"now":of("current_temperature"),
                "min":of("min_temp"),"max":of("max_temp"),"danger":client::is_security(e)})
        })
        .collect())
}
/// What Home Assistant calls the device with this id.
pub(super) async fn name(c: &Config, id: &str) -> Result<String> {
    Ok(named(c, id).await?.swap_remove(0).name)
}
pub(super) async fn run(c: &Config, name: &str, a: &Value) -> Result<String> {
    match name {
        "home_devices" => {
            let words = a["words"].as_str().unwrap_or_default().trim();
            let all = client(c).entities().await?;
            let entities: Vec<Entity> = if words.is_empty() {
                all.into_iter().filter(worth_listing).collect()
            } else {
                client::find(&all, words)
            };
            if entities.is_empty() {
                return Ok(if words.is_empty() {
                    "Home Assistant has no lights, switches, climate, scenes or sensors."
                } else {
                    "Nothing matches."
                }
                .into());
            }
            let mut sorted = entities.clone();
            sorted.sort_by_key(|e| {
                (
                    if e.area.is_empty() {
                        "~".to_owned()
                    } else {
                        e.area.clone()
                    },
                    e.name.to_lowercase(),
                )
            });
            let mut lines: Vec<String> = Vec::new();
            let mut area: Option<String> = None;
            for e in sorted.iter().take(MAX_LISTED) {
                let here = if e.area.is_empty() {
                    "No area"
                } else {
                    &e.area
                };
                if area.as_deref() != Some(here) {
                    lines.push(format!("{here}:"));
                    area = Some(here.to_owned());
                }
                lines.push(format!("  {}", client::describe(e)));
            }
            if entities.len() > MAX_LISTED {
                lines.push(format!(
                    "[{} more; give words to narrow]",
                    entities.len() - MAX_LISTED
                ));
            }
            Ok(lines.join("\n"))
        }
        "home_state" => Ok(named(c, a["name"].as_str().unwrap_or_default())
            .await?
            .iter()
            .take(20)
            .map(client::describe)
            .collect::<Vec<_>>()
            .join("\n")),
        _ => {
            let action = action(a)?;
            let found = named(c, a["name"].as_str().unwrap_or_default()).await?;
            let calls = found
                .iter()
                .map(|e| service(e, &action, &a["value"]).map(|s| (e, s)))
                .collect::<Result<Vec<_>>>()?;
            let api = client(c);
            for (e, (domain, svc, data)) in &calls {
                let mut data = data.clone();
                data["entity_id"] = json!(e.id);
                api.call(domain, svc, &data).await?;
            }
            let after = api.entities().await?;
            let mut lines = vec![format!(
                "Done for {} device{}:",
                calls.len(),
                if calls.len() == 1 { "" } else { "s" }
            )];
            for (e, _) in &calls {
                let now = after.iter().find(|x| x.id == e.id).unwrap_or(e);
                lines.push(format!("  {}", client::describe(now)));
            }
            Ok(lines.join("\n"))
        }
    }
}
