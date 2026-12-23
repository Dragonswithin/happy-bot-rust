//! The settings of a Linux desktop, for `controls`.
//!
//! `state` reads them and `change` changes them, through the program or service
//! that the desktop brings for each: PipeWire's `wpctl`, PowerDevil, NetworkManager,
//! BlueZ, UPower, KWin and Plasma, or GNOME's settings. Without it only that
//! setting is unavailable.
use super::{Fault, Result, Value, arguments, json};
use crate::session::{bus, process};
use std::time::Duration;

#[path = "linux/change.rs"]
mod change;
#[path = "linux/state.rs"]
mod state;
pub(super) use change::apply;
pub(in crate::session) use state::locked;
pub(super) use state::{item, schemes};

pub(in crate::session) const NAMES: &[&str] = &[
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
/// What the quick settings show.
pub(super) const SHOWN: &[&str] = &[
    "volume",
    "brightness",
    "wifi",
    "bluetooth",
    "dnd",
    "night_light",
    "power_profile",
    "keyboard",
    "battery",
];

/// PipeWire can amplify.
pub(super) const LOUDEST: i32 = 150;

pub(super) async fn media(a: &Value) -> Result<String> {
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
/// Show what a typed command did, as Plasma does for its own keys.
pub(super) fn announce(icon: &'static str, title: String) {
    tokio::spawn(async move {
        let _ = tokio::time::timeout(Duration::from_secs(1), async {
            if let Ok(proxy) = bus::proxy(
                "org.kde.plasmashell",
                "/org/kde/osdService",
                "org.kde.osdService",
            )
            .await
            {
                let _ = proxy.call::<_, _, ()>("showText", &(icon, title)).await;
            }
        })
        .await;
    });
}
