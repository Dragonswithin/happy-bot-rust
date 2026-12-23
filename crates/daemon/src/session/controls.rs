//! Direct Quick Settings, typed commands and approved model actions share
//! a typed implementation and the same per-group switches. `undo_change`
//! reverses its own kinds, asks `tools::reversal` first for files, hands a run of
//! pictures from a phone to `phone::undo_saves` and hands
//! device and settings kinds to `system_tools::reverse`; `danger` also applies
//! that owner's rules. A paired phone comes through `for_phone`, which refuses
//! everything that is `danger`, or with a signature through `confirmed_for_phone`.
//! Without a desktop (`always_on`) a control or command whose tool needs one says so
//! and is not suggested.
mod change;
mod commands;
mod state;
use super::{
    Session, always_on,
    api::{Fault, Input, Result},
    bus, notify, permissions, process, reminders, tools,
    turns::Client,
    undo,
};
use serde_json::{Value, json};
#[cfg(target_os = "linux")]
pub(super) use state::locked;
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
    if let Some(result) = tools::reversal::undo(s, &entry).await {
        return result;
    }
    let name = match entry["kind"].as_str() {
        Some("wallpaper") => {
            if !tools::enabled(&s.settings().value, "set_wallpaper") {
                return Err(Fault::denied("The tool for this change is switched off."));
            }
            let report = super::wallpapers::undo(&entry["data"]).await?;
            undo::mark(&entry["id"])?;
            return Ok(report);
        }
        // The pictures that one phone sent in a row. The phone's own list knows them.
        Some("phone_saves") => {
            let report = super::phone::undo_saves(&entry["data"]).await?;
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
            notify::show(title, body, false).await?;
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
/// The controls as they are now, with `locked` for the screen.
pub(super) async fn view() -> Value {
    let (mut all, locked) = tokio::join!(state::read(), state::locked());
    all["locked"] = json!(locked);
    all
}
/// One control changed from a phone, answered with the state read back. A phone can lock
/// the screen and never unlock it.
pub(super) async fn set_for_phone(s: &Session, client: &Client, r: &Input) -> Result {
    let key = r.arg("setting");
    let lock = key == "lock";
    let (name, args) = if lock {
        if r.body["value"] != true {
            return Err(Fault::invalid("Unlock the screen at the computer."));
        }
        ("session_action", json!({"action":"lock"}))
    } else {
        setting(key, &r.body["value"])?
    };
    let message = for_phone(s, client, name, args).await?;
    // The lock screen needs a moment to come up.
    for _ in 0..if lock { 12 } else { 0 } {
        if state::locked().await != Some(false) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let mut result = view().await;
    result["message"] = message.into();
    Ok(result)
}
pub(super) async fn for_phone(
    s: &Session,
    client: &Client,
    name: &str,
    args: Value,
) -> Result<String> {
    if danger(name, &args) {
        return Err(Fault::denied("Do this at the computer."));
    }
    direct(s, name, args, "the phone", client).await
}
/// A tool that may be `danger`. The caller has the person's signature for it.
pub(super) async fn confirmed_for_phone(
    s: &Session,
    client: &Client,
    name: &str,
    args: Value,
) -> Result<String> {
    direct(s, name, args, "the phone", client).await
}
/// What a typed command would do, when it is one that a phone may run.
pub(super) fn command_title(s: &Session, text: &str) -> Option<String> {
    let c = commands::parse(text)?;
    let possible = !(always_on::on() && tools::needs_desktop(c.tool));
    (possible && !danger(c.tool, &c.args) && tools::enabled(&s.settings().value, c.tool))
        .then_some(c.title)
}
/// Runs a typed command for a phone. The words are read again here.
pub(super) async fn command_for_phone(s: &Session, client: &Client, text: &str) -> Result {
    let c = commands::parse(text)
        .ok_or_else(|| Fault::invalid("That is not a command Happy Bot knows."))?;
    let message = for_phone(s, client, c.tool, c.args).await?;
    Ok(json!({"ok":true,"title":c.title,"message":message}))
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
    let mut result = state::read().await;
    if let Some(message) = message {
        result["message"] = message.into()
    }
    Ok(result)
}

pub(super) fn row(text: &str) -> Option<Value> {
    let c = commands::parse(text)?;
    // A command that needs a desktop is not offered where there is none.
    if always_on::on() && tools::needs_desktop(c.tool) {
        return None;
    }
    Some(
        json!({"kind":"quick","title":c.title,"icon":c.icon,"subtitle":"Command · Press Enter to do it","action":{"type":"command","target":text.split_whitespace().collect::<Vec<_>>().join(" ")}}),
    )
}
pub(super) async fn activate(s: &Session, text: &str) -> Option<Result> {
    let c = commands::parse(text)?;
    let result = direct(s, c.tool, c.args, "the search bar", &Client::Computer).await;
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
