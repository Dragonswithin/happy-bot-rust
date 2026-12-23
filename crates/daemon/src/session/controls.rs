//! Direct Quick Settings, typed commands and approved model actions share
//! a typed implementation and the same per-group switches. `undo_change`
//! reverses its own kinds, asks `tools::reversal` first for files, hands a run of
//! pictures from a phone to `phone::undo_saves` and hands
//! device and settings kinds to `system_tools::reverse`; `danger` also applies
//! that owner's rules.
//!
//! This file holds what is the same everywhere. `system` reads and changes the
//! computer: `linux` with the programs and services of the desktop, `windows`
//! with Windows itself. Its `NAMES` say which tools exist there. A typed command
//! for a tool that does not exist is no command.
//!
//! `paired` is the way in for a paired phone, only on Linux, where phones are
//! listened for. Without a desktop (`always_on`) a control or command whose tool
//! needs one says so and is not suggested.
mod arguments;
mod commands;
#[cfg(target_os = "linux")]
mod paired;
#[cfg(target_os = "linux")]
#[path = "controls/linux.rs"]
mod system;
#[cfg(windows)]
#[path = "controls/windows.rs"]
mod system;
use super::{
    Session, always_on,
    api::{Fault, Input, Result},
    notify, permissions, reminders, tools,
    turns::Client,
    undo,
};
#[cfg(target_os = "linux")]
pub(super) use paired::{
    command_for_phone, command_title, confirmed_for_phone, for_phone, set_for_phone, view,
};
use serde_json::{Value, json};
use std::time::Duration;
pub(super) use system::NAMES;
#[cfg(target_os = "linux")]
pub(super) use system::locked;
#[cfg(windows)]
pub(super) use system::silent;
use tokio::sync::{Mutex, Semaphore};

static CHANGES: Mutex<()> = Mutex::const_new(());
static READS: Semaphore = Semaphore::const_new(3);
pub(super) fn danger(name: &str, args: &Value) -> bool {
    name == "session_action"
        && matches!(
            args["action"].as_str(),
            Some("logout" | "restart" | "shutdown")
        )
        || super::system_tools::danger(name, args)
}
async fn reverse(s: &Session, id: &str) -> Result<String> {
    let entry = undo::target(id)?;
    if let Some(result) = tools::reversal::undo(s, &entry).await {
        return result;
    }
    let name = match entry["kind"].as_str() {
        #[cfg(target_os = "linux")]
        Some("wallpaper") => {
            if !tools::enabled(&s.settings().value, "set_wallpaper") {
                return Err(Fault::denied("The tool for this change is switched off."));
            }
            let report = super::wallpapers::undo(&entry["data"]).await?;
            undo::mark(&entry["id"])?;
            return Ok(report);
        }
        // The pictures that one phone sent in a row. The phone's own list knows them,
        // and its owner marks the entry when it is through.
        Some("phone_saves") => return super::phone::undo_saves(&entry).await,
        Some(kind @ ("window" | "widget_added")) => {
            let tool = if kind == "window" {
                "arrange_window"
            } else {
                "remove_widget"
            };
            if !tools::enabled(&s.settings().value, tool) {
                return Err(Fault::denied("The tool for this change is switched off."));
            }
            let msg = tools::undo_desktop(kind, &entry["data"]).await?;
            undo::mark(&entry["id"])?;
            return Ok(msg);
        }
        Some("volume") => "set_volume",
        Some("brightness") => "set_brightness",
        Some("color_scheme") => "set_color_scheme",
        Some("power_profile") => "set_power_profile",
        Some("night_light") => "set_night_light",
        Some(kind) if let Some(tool) = super::system_tools::owner(kind) => {
            if !tools::enabled(&s.settings().value, tool) {
                return Err(Fault::denied("The tool for this change is switched off."));
            }
            let report = super::system_tools::reverse(kind, &entry["data"])
                .await
                .ok_or_else(|| Fault::invalid("That change cannot be undone here."))??;
            undo::mark(&entry["id"])?;
            return Ok(report);
        }
        _ => return Err(Fault::invalid("That change cannot be undone here.")),
    };
    if !tools::enabled(&s.settings().value, name) {
        return Err(Fault::denied("The tool for this change is switched off."));
    }
    let report = system::apply(name, &entry["data"], false).await?;
    undo::mark(&entry["id"])?;
    Ok(report)
}
pub(super) async fn run(s: &Session, name: &str, a: &Value) -> Result<String> {
    Ok(match name {
        "get_volume" => {
            let v = system::item("volume").await?;
            format!(
                "Volume {}%{}",
                v["percent"],
                if v["muted"] == true { ", muted" } else { "" }
            )
        }
        "get_brightness" => format!(
            "Screen brightness {}%.",
            system::item("brightness").await?["percent"]
        ),
        "keyboard_layouts" => system::item("keyboard").await?.to_string(),
        "get_power_profile" => system::item("power_profile").await?.to_string(),
        "battery_status" => system::item("battery").await?.to_string(),
        #[cfg(target_os = "linux")]
        "list_color_schemes" => {
            let (names, current) = system::schemes().await?;
            format!("Current: {current}\nAvailable: {}", names.join(", "))
        }
        "media_control" => system::media(a).await?,
        "send_notification" => {
            let title = arguments::text(a, "title")?;
            let body = a["body"].as_str().unwrap_or("");
            notify::show(title, body, false).await?;
            "Notification shown.".into()
        }
        _ => {
            let _guard = CHANGES.lock().await;
            if name == "undo_change" {
                reverse(s, a["id"].as_str().unwrap_or("")).await?
            } else {
                system::apply(name, a, true).await?
            }
        }
    })
}
async fn direct(
    s: &Session,
    name: &str,
    args: Value,
    source: &str,
    client: &Client,
) -> Result<String> {
    if !tools::enabled(&s.settings().value, name) {
        return Err(Fault::denied(
            "The tools for this are switched off in Happy Bot's settings.",
        ));
    }
    if always_on::on() && tools::needs_desktop(name) {
        return Err(always_on::no_desktop("it cannot do that."));
    }
    let result = if name == "set_reminder" {
        reminders::run(name, &args)
    } else {
        run(s, name, &args).await
    };
    let outcome = if result.is_ok() { "ran" } else { "failed" };
    let risk = if danger(name, &args) {
        "danger"
    } else {
        "change"
    };
    let _ = permissions::audit_for(
        &json!({"name":name,"arguments":args}),
        risk,
        &format!("{outcome} from {source}"),
        client,
        None,
    );
    result
}
/// The tool behind one Quick Settings control and its new value.
fn setting(key: &str, v: &Value) -> Result<(&'static str, Value)> {
    if v.is_null() {
        return Err(Fault::invalid("Choose a setting value."));
    }
    Ok(match key {
        "volume" => ("set_volume", json!({"percent":v})),
        "mute" => ("set_volume", json!({"mute":v})),
        "brightness" => ("set_brightness", json!({"percent":v})),
        radio @ ("wifi" | "bluetooth") => ("set_radio", json!({"radio":radio,"enabled":v})),
        "dnd" if v.is_boolean() => ("do_not_disturb", json!({"minutes":if v==true{1440}else{0}})),
        "night_light" => ("set_night_light", json!({"enabled":v})),
        "power_profile" => ("set_power_profile", json!({"profile":v})),
        "keyboard" => ("set_keyboard_layout", json!({"layout":v})),
        _ => return Err(Fault::invalid("Choose a Quick Settings control.")),
    })
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    let mut message = None;
    if r.path == "/quick-settings/session" {
        let action = r.arg("action");
        let args = json!({"action":action});
        if danger("session_action", &args) && r.body["confirmed"] != true {
            return Err(Fault::invalid(
                "This closes every application. Confirm it first.",
            ));
        }
        let computer = &Client::Computer;
        let message = direct(s, "session_action", args, "the power buttons", computer).await?;
        return Ok(json!({"ok":true,"message":message}));
    }
    let _permit = READS
        .try_acquire()
        .map_err(|_| Fault::new("busy", "Quick Settings is busy."))?;
    if r.method == axum::http::Method::POST {
        let (name, args) = setting(r.arg("setting"), &r.body["value"])?;
        message = Some(direct(s, name, args, "the quick settings", &Client::Computer).await?)
    }
    let mut result = read().await;
    if let Some(message) = message {
        result["message"] = message.into()
    }
    Ok(result)
}

/// The state of everything this computer has, for the page.
async fn read() -> Value {
    let mut out = json!({"ok":true});
    let replies = futures_util::future::join_all(
        system::SHOWN
            .iter()
            .map(|key| tokio::time::timeout(Duration::from_secs(3), system::item(key))),
    )
    .await;
    for (key, v) in system::SHOWN.iter().zip(replies) {
        out[*key] = v.ok().and_then(|x| x.ok()).unwrap_or_default();
    }
    out
}

/// A complete command that can be done here.
fn command(text: &str) -> Option<commands::Command> {
    commands::parse(text)
        .filter(|c| c.tool == "set_reminder" || NAMES.contains(&c.tool))
        .filter(|c| {
            c.tool != "set_volume" || c.args["percent"].as_i64() <= Some(system::LOUDEST.into())
        })
}
pub(super) fn row(text: &str) -> Option<Value> {
    let c = command(text)?;
    // A command that needs a desktop is not offered where there is none.
    if always_on::on() && tools::needs_desktop(c.tool) {
        return None;
    }
    Some(
        json!({"kind":"quick","title":c.title,"icon":c.icon,"subtitle":"Command · Press Enter to do it","action":{"type":"command","target":text.split_whitespace().collect::<Vec<_>>().join(" ")}}),
    )
}
pub(super) async fn activate(s: &Session, text: &str) -> Option<Result> {
    let c = command(text)?;
    let result = direct(s, c.tool, c.args, "the search bar", &Client::Computer).await;
    if result.is_ok() {
        system::announce(c.icon, c.title);
    }
    Some(result.map(|message| json!({"ok":true,"message":message})))
}
