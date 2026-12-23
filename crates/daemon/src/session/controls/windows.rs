//! The settings of a Windows computer, for `controls`: the volume, the battery,
//! the media keys, the radios and the buttons of the Start menu.
//!
//! `happy_bot_platform::windows` has the parts of Windows behind them. The
//! brightness, the night light and the color scheme are not here yet
//! (docs/WINDOWS.md).
use super::{
    Fault, Result, Value,
    arguments::{boolean, percent, remember, text},
    json,
};
use crate::session::api::blocking;
use happy_bot_platform::{
    mixer::{self, Side},
    players::{self, Press},
    power::{self, Charge, Leave},
    radios::{self, Kind},
};
use std::io;

pub(in crate::session) const NAMES: &[&str] = &[
    "get_volume",
    "set_volume",
    "media_control",
    "session_action",
    "set_radio",
    "send_notification",
    "battery_status",
    "undo_change",
];
/// What the quick settings show.
pub(super) const SHOWN: &[&str] = &["volume", "wifi", "bluetooth", "battery"];
/// Windows has nothing above its full volume.
pub(super) const LOUDEST: i32 = 100;

/// A failure of the sound devices, in words.
pub(in crate::session) fn silent(side: Side, e: &io::Error) -> Fault {
    if e.kind() == io::ErrorKind::NotFound {
        Fault::missing(match side {
            Side::Output => "This computer has no sound output.",
            Side::Input => "This computer has no microphone.",
        })
    } else {
        Fault::failed(format!("Windows could not change the sound: {e}."))
    }
}
pub(super) async fn item(key: &str) -> Result {
    match key {
        "volume" => {
            let level =
                blocking(|| mixer::level(Side::Output).map_err(|e| silent(Side::Output, &e)));
            let level = level.await?;
            Ok(json!({"percent":level.percent,"muted":level.muted}))
        }
        "wifi" | "bluetooth" => {
            let kind = if key == "wifi" {
                Kind::Wifi
            } else {
                Kind::Bluetooth
            };
            blocking(move || {
                let on = radios::on(kind).map_err(|e| deaf(kind, &e))?;
                let on = on.ok_or_else(|| deaf(kind, &io::ErrorKind::NotFound.into()))?;
                Ok(match kind {
                    Kind::Wifi => {
                        let network = radios::network().ok().flatten().unwrap_or_default();
                        json!({"on":on,"network":network})
                    }
                    Kind::Bluetooth => json!({"on":on}),
                })
            })
            .await
        }
        "battery" => {
            let battery =
                power::battery().ok_or_else(|| Fault::missing("This computer has no battery."))?;
            let state = match battery.charge {
                Charge::Falling => "discharging",
                Charge::Rising => "charging",
                Charge::Full => "full",
                Charge::Resting => "plugged in, not charging",
            };
            Ok(json!({"percent":battery.percent,"state":state}))
        }
        _ => Err(Fault::new("unavailable", "This setting is not available.")),
    }
}
fn word(kind: Kind) -> &'static str {
    match kind {
        Kind::Wifi => "Wi-Fi",
        Kind::Bluetooth => "Bluetooth",
    }
}
/// A failure of a radio, in words.
fn deaf(kind: Kind, e: &io::Error) -> Fault {
    let word = word(kind);
    match e.kind() {
        io::ErrorKind::NotFound => Fault::missing(format!("This computer has no {word}.")),
        io::ErrorKind::PermissionDenied => {
            Fault::denied(format!("Windows did not switch {word}: {e}."))
        }
        _ => Fault::failed(format!("Windows did not switch {word}: {e}.")),
    }
}
async fn radio(a: &Value) -> Result<String> {
    let on = boolean(a, "enabled")?;
    let kind = match text(a, "radio")? {
        "wifi" => Kind::Wifi,
        "bluetooth" => Kind::Bluetooth,
        _ => return Err(Fault::invalid("Choose Wi-Fi or Bluetooth.")),
    };
    blocking(move || radios::switch(kind, on).map_err(|e| deaf(kind, &e))).await?;
    let state = if on { "on" } else { "off" };
    Ok(format!("{} turned {state}.", word(kind)))
}
/// Hand an action to the first player whose name has `player` in it.
pub(super) async fn media(a: &Value) -> Result<String> {
    let (press, word) = match a["action"].as_str() {
        Some("play_pause") => (Press::PlayPause, "PlayPause"),
        Some("play") => (Press::Play, "Play"),
        Some("pause") => (Press::Pause, "Pause"),
        Some("stop") => (Press::Stop, "Stop"),
        Some("next") => (Press::Next, "Next"),
        Some("previous") => (Press::Previous, "Previous"),
        _ => return Err(Fault::invalid("Choose a player action.")),
    };
    let wanted = a["player"].as_str().unwrap_or_default().to_lowercase();
    blocking(move || {
        let player = players::players()
            .map_err(|e| Fault::failed(format!("Windows did not name the players: {e}.")))?
            .into_iter()
            .find(|p| p.name.to_lowercase().contains(&wanted))
            .ok_or_else(|| Fault::missing("No matching media player is running."))?;
        match player.press(press) {
            Ok(true) => Ok(format!("Sent {word} to {}.", player.name)),
            Ok(false) => Err(Fault::failed(format!(
                "{} did not take {word}.",
                player.name
            ))),
            Err(e) => Err(Fault::failed(format!(
                "{} did not answer: {e}.",
                player.name
            ))),
        }
    })
    .await
}
async fn session(action: &str) -> Result<String> {
    let how = match action {
        "lock" => Leave::Lock,
        "suspend" => Leave::Sleep,
        "logout" => Leave::SignOut,
        "restart" => Leave::Restart,
        "shutdown" => Leave::ShutDown,
        _ => return Err(Fault::invalid("Choose a session action.")),
    };
    // Sleep returns only after waking up, which nothing should wait for.
    let asked = tokio::task::spawn_blocking(move || power::leave(how));
    if let Ok(done) = tokio::time::timeout(std::time::Duration::from_secs(2), asked).await {
        done.map_err(|_| Fault::failed("Windows did not answer."))?
            .map_err(|e| Fault::failed(format!("Windows did not do it: {e}.")))?;
    }
    Ok(format!("Requested {action}."))
}
pub(super) async fn apply(name: &str, a: &Value, record: bool) -> Result<String> {
    match name {
        "set_volume" => {
            let wanted = (!a["percent"].is_null())
                .then(|| percent(a, 0, LOUDEST))
                .transpose()?;
            let mute = (!a["mute"].is_null())
                .then(|| boolean(a, "mute"))
                .transpose()?;
            if wanted.is_none() && mute.is_none() {
                return Err(Fault::invalid("Choose a volume or mute state."));
            }
            let (before, now) = blocking(move || {
                let side = Side::Output;
                let before = mixer::level(side).map_err(|e| silent(side, &e))?;
                let now = mixer::set(side, wanted.map(|p| p as u8), mute);
                Ok((before, now.map_err(|e| silent(side, &e))?))
            })
            .await?;
            Ok(remember(
                record,
                "volume",
                &format!(
                    "Volume {}%{}.",
                    now.percent,
                    if now.muted { ", muted" } else { "" }
                ),
                json!({"percent":before.percent,"mute":before.muted}),
            ))
        }
        "set_radio" => radio(a).await,
        "session_action" => session(text(a, "action")?).await,
        _ => Err(Fault::invalid("Unknown desktop setting.")),
    }
}
/// Windows shows nothing for a typed command. Its effect is heard or seen.
pub(super) fn announce(_: &'static str, _: String) {}
