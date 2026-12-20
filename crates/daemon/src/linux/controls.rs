//! Direct Quick Settings, typed commands and approved model actions share
//! a typed implementation and the same per-group switches. `undo_change`
//! reverses its own kinds and hands device and settings kinds to
//! `system_tools::reverse`; `danger` also applies that owner's rules.
mod change;
mod commands;
mod state;
use super::{
    Session,
    api::{Fault, Input, Result},
    bus, permissions, process, reminders, tools, undo,
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::{Mutex, Semaphore};

static CHANGES: Mutex<()> = Mutex::const_new(());
static READS: Semaphore = Semaphore::const_new(3);
pub(super) const NAMES: &[&str] = &[
    "get_volume",
    "set_volume",
    "media_control",
    "set_radio",
    "list_color_schemes",
    "set_color_scheme",
    "session_action",
    "send_notification",
    "get_brightness",
    "set_brightness",
    "get_power_profile",
    "set_power_profile",
    "set_night_light",
    "do_not_disturb",
    "battery_status",
    "keyboard_layouts",
    "set_keyboard_layout",
    "undo_change",
];
async fn read_command(name: &str, args: &[&str]) -> Result<String> {
    let out = process::run(
        process::command(name)?.env("LC_ALL", "C").args(args),
        &[],
        256 * 1024,
        6,
    )
    .await?;
    if !out.success {
        return Err(Fault::failed(format!(
            "{name} could not complete that request."
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
pub(super) fn danger(name: &str, args: &Value) -> bool {
    name == "session_action"
        && matches!(
            args["action"].as_str(),
            Some("logout" | "restart" | "shutdown")
        )
        || super::system_tools::danger(name, args)
}
async fn media(a: &Value) -> Result<String> {
    let method = match a["action"].as_str() {
        Some("play_pause") => "PlayPause",
        Some("play") => "Play",
        Some("pause") => "Pause",
        Some("stop") => "Stop",
        Some("next") => "Next",
        Some("previous") => "Previous",
        _ => return Err(Fault::invalid("Choose a player action.")),
    };
    let names: Vec<String> = bus::proxy(
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .await?
    .call("ListNames", &())
    .await
    .map_err(bus::unavailable)?;
    let wanted = a["player"].as_str().unwrap_or("").to_lowercase();
    let target = names
        .iter()
        .find(|s| s.starts_with("org.mpris.MediaPlayer2.") && s.to_lowercase().contains(&wanted))
        .ok_or_else(|| Fault::missing("No matching media player is running."))?;
    bus::proxy(
        target,
        "/org/mpris/MediaPlayer2",
        "org.mpris.MediaPlayer2.Player",
    )
    .await?
    .call::<_, _, ()>(method, &())
    .await
    .map_err(bus::unavailable)?;
    Ok(format!("Sent {method} to {target}."))
}
async fn reverse(s: &Session, id: &str) -> Result<String> {
    let entry = undo::target(id)?;
    let name = match entry["kind"].as_str() {
        Some("file_created" | "file_replaced") => {
            let tool = entry["data"]["tool"]
                .as_str()
                .ok_or_else(|| Fault::invalid("Unknown change."))?;
            if !tools::enabled(&s.settings().value, tool) {
                return Err(Fault::denied("This tool is switched off."));
            }
            let msg = super::documents::restore(&entry)?;
            undo::mark(&entry["id"])?;
            if tool.ends_with("_todo") {
                let warning = super::tasks::resync(s).unwrap_or_else(|e| e.message);
                if !warning.is_empty() {
                    return Ok(format!("{msg}\n{warning}"));
                }
            }
            return Ok(msg);
        }
        Some("wallpaper") => {
            if !tools::enabled(&s.settings().value, "set_wallpaper") {
                return Err(Fault::denied("The tool for this change is switched off."));
            }
            let report = super::wallpapers::undo(&entry["data"]).await?;
            undo::mark(&entry["id"])?;
            return Ok(report);
        }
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
        Some(kind) if tools::reversal::KINDS.contains(&kind) => {
            let tool = entry["data"]["tool"].as_str().unwrap_or("move_path");
            if !tools::enabled(&s.settings().value, tool) {
                return Err(Fault::denied("This tool is switched off."));
            }
            let msg = tools::reversal::reverse(&entry).await?;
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
    let report = change::apply(name, &entry["data"], false).await?;
    undo::mark(&entry["id"])?;
    Ok(report)
}
pub(super) async fn run(s: &Session, name: &str, a: &Value) -> Result<String> {
    Ok(match name {
        "get_volume" => {
            let v = state::item("volume").await?;
            format!(
                "Volume {}%{}",
                v["percent"],
                if v["muted"] == true { ", muted" } else { "" }
            )
        }
        "get_brightness" => format!(
            "Screen brightness {}%.",
            state::item("brightness").await?["percent"]
        ),
        "keyboard_layouts" => state::item("keyboard").await?.to_string(),
        "get_power_profile" => state::item("power_profile").await?.to_string(),
        "battery_status" => state::item("battery").await?.to_string(),
        "list_color_schemes" => {
            let (names, current) = state::schemes().await?;
            format!("Current: {current}\nAvailable: {}", names.join(", "))
        }
        "media_control" => media(a).await?,
        "send_notification" => {
            let title = change::text(a, "title")?;
            let body = a["body"].as_str().unwrap_or("");
            process::text("notify-send", &["--app-name=Happy Bot", "--", title, body]).await?;
            "Notification shown.".into()
        }
        _ => {
            let _guard = CHANGES.lock().await;
            if name == "undo_change" {
                reverse(s, a["id"].as_str().unwrap_or("")).await?
            } else {
                change::apply(name, a, true).await?
            }
        }
    })
}
async fn direct(s: &Session, name: &str, args: Value, source: &str) -> Result<String> {
    if !tools::enabled(&s.settings().value, name) {
        return Err(Fault::denied(
            "The tools for this are switched off in Happy Bot's settings.",
        ));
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
    let _ = permissions::audit(
        &json!({"name":name,"arguments":args}),
        risk,
        &format!("{outcome} from {source}"),
    );
    result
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
        let message = direct(s, "session_action", args, "the power buttons").await?;
        return Ok(json!({"ok":true,"message":message}));
    }
    let _permit = READS
        .try_acquire()
        .map_err(|_| Fault::new("busy", "Quick Settings is busy."))?;
    if r.method == axum::http::Method::POST {
        let v = &r.body["value"];
        if v.is_null() {
            return Err(Fault::invalid("Choose a setting value."));
        }
        let (name, args) = match r.arg("setting") {
            "volume" => ("set_volume", json!({"percent":v})),
            "mute" => ("set_volume", json!({"mute":v})),
            "brightness" => ("set_brightness", json!({"percent":v})),
            radio @ ("wifi" | "bluetooth") => ("set_radio", json!({"radio":radio,"enabled":v})),
            "dnd" if v.is_boolean() => {
                ("do_not_disturb", json!({"minutes":if v==true{1440}else{0}}))
            }
            "night_light" => ("set_night_light", json!({"enabled":v})),
            "power_profile" => ("set_power_profile", json!({"profile":v})),
            "keyboard" => ("set_keyboard_layout", json!({"layout":v})),
            _ => return Err(Fault::invalid("Choose a Quick Settings control.")),
        };
        message = Some(direct(s, name, args, "the quick settings").await?)
    }
    let mut result = state::read().await;
    if let Some(message) = message {
        result["message"] = message.into()
    }
    Ok(result)
}

pub(super) fn row(text: &str) -> Option<Value> {
    let c = commands::parse(text)?;
    Some(
        json!({"kind":"quick","title":c.title,"icon":c.icon,"subtitle":"Command · Press Enter to do it","action":{"type":"command","target":text.split_whitespace().collect::<Vec<_>>().join(" ")}}),
    )
}
pub(super) async fn activate(s: &Session, text: &str) -> Option<Result> {
    let c = commands::parse(text)?;
    let result = direct(s, c.tool, c.args, "the search bar").await;
    if result.is_ok() {
        tokio::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(1), async {
                if let Ok(proxy) = bus::proxy(
                    "org.kde.plasmashell",
                    "/org/kde/osdService",
                    "org.kde.osdService",
                )
                .await
                {
                    let _ = proxy.call::<_, _, ()>("showText", &(c.icon, c.title)).await;
                }
            })
            .await;
        });
    }
    Some(result.map(|message| json!({"ok":true,"message":message})))
}
