use super::{Fault, Result, Value, bus, json, read_command, state, undo};
use crate::session::{bus::unavailable, process};
use std::{collections::HashMap, time::Duration};
use tokio::sync::Mutex;

pub(super) fn text<'a>(a: &'a Value, key: &str) -> Result<&'a str> {
    a[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() < 4096 && !s.contains('\0'))
        .ok_or_else(|| Fault::invalid(format!("Enter a valid {key}.")))
}
fn boolean(a: &Value, key: &str) -> Result<bool> {
    a[key]
        .as_bool()
        .ok_or_else(|| Fault::invalid("This setting is on or off."))
}
fn percent(a: &Value, lo: i32, hi: i32) -> Result<i32> {
    a["percent"]
        .as_f64()
        .filter(|n| *n >= lo as f64 && *n <= hi as f64)
        .map(|n| n.round_ties_even() as i32)
        .ok_or_else(|| Fault::invalid(format!("Choose a percentage between {lo} and {hi}.")))
}
fn remember(record: bool, name: &str, summary: &str, value: Value) -> String {
    if record && undo::record(name, summary, value).is_err() {
        format!("{summary} Undo could not be saved.")
    } else {
        summary.to_owned()
    }
}
static INHIBITOR: Mutex<Option<(u32, u64)>> = Mutex::const_new(None);
static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
async fn dnd(a: &Value) -> Result<String> {
    let minutes = if a["off"] == true {
        0.
    } else {
        a["minutes"]
            .as_f64()
            .filter(|v| *v == 0. || (1.0..=1440.).contains(v))
            .ok_or_else(|| {
                Fault::invalid("Choose 1 to 1440 minutes, or zero to end Do Not Disturb.")
            })?
    };
    let proxy = state::notifications().await?;
    let mut held = INHIBITOR.lock().await;
    if let Some((old, _)) = *held {
        proxy
            .call::<_, _, ()>("UnInhibit", &(old,))
            .await
            .map_err(unavailable)?;
        *held = None
    }
    if minutes == 0. {
        return Ok("Happy Bot released Do Not Disturb.".into());
    }
    let empty = HashMap::<&str, zbus::zvariant::Value>::new();
    let cookie: u32 = proxy
        .call("Inhibit", &("happy-bot", "Do Not Disturb", empty))
        .await
        .map_err(unavailable)?;
    let id = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    *held = Some((cookie, id));
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs_f64(minutes * 60.)).await;
        let mut held = INHIBITOR.lock().await;
        if *held == Some((cookie, id)) {
            let _ = proxy.call::<_, _, ()>("UnInhibit", &(cookie,)).await;
            *held = None;
        }
    });
    Ok(format!("Do Not Disturb is on for {minutes} minutes."))
}
pub(super) async fn session(action: &str) -> Result<String> {
    match action {
        "lock" => {
            process::text("loginctl", &["lock-session"]).await?;
        }
        "suspend" => {
            process::text("systemctl", &["suspend"]).await?;
        }
        "logout" | "restart" | "shutdown" => {
            if bus::desktop("GNOME") {
                let proxy = bus::proxy(
                    "org.gnome.SessionManager",
                    "/org/gnome/SessionManager",
                    "org.gnome.SessionManager",
                )
                .await?;
                match action {
                    "logout" => proxy.call::<_, _, ()>("Logout", &(0u32,)).await,
                    "restart" => proxy.call::<_, _, ()>("Reboot", &()).await,
                    _ => proxy.call::<_, _, ()>("Shutdown", &()).await,
                }
                .map_err(unavailable)?;
            } else {
                let method = match action {
                    "logout" => "logout",
                    "restart" => "logoutAndReboot",
                    _ => "logoutAndShutdown",
                };
                bus::proxy("org.kde.Shutdown", "/Shutdown", "org.kde.Shutdown")
                    .await?
                    .call::<_, _, ()>(method, &())
                    .await
                    .map_err(unavailable)?;
            }
        }
        _ => return Err(Fault::invalid("Choose a session action.")),
    }
    Ok(format!("Requested {action}."))
}
pub(super) async fn apply(name: &str, a: &Value, record: bool) -> Result<String> {
    Ok(match name {
        "set_volume" => {
            let p = (!a["percent"].is_null())
                .then(|| percent(a, 0, 150))
                .transpose()?;
            let mute = (!a["mute"].is_null())
                .then(|| boolean(a, "mute"))
                .transpose()?;
            if p.is_none() && mute.is_none() {
                return Err(Fault::invalid("Choose a volume or mute state."));
            }
            let previous = state::item("volume").await?;
            let set = |p: f64| async move {
                read_command(
                    "wpctl",
                    &["set-volume", state::SINK, &format!("{:.2}", p / 100.)],
                )
                .await
            };
            if let Some(p) = p {
                set(p as f64).await?;
            }
            if let Some(m) = mute
                && let Err(e) = read_command(
                    "wpctl",
                    &["set-mute", state::SINK, if m { "1" } else { "0" }],
                )
                .await
            {
                if p.is_some()
                    && let Some(v) = previous["percent"].as_f64()
                {
                    let _ = set(v).await;
                }
                return Err(e);
            }
            let volume = p.unwrap_or(previous["percent"].as_i64().unwrap_or_default() as i32);
            let muted = mute.unwrap_or(previous["muted"] == true);
            remember(
                record,
                "volume",
                &format!("Volume {volume}%{}.", if muted { ", muted" } else { "" }),
                json!({"percent":previous["percent"],"mute":previous["muted"]}),
            )
        }
        "set_brightness" => {
            let p = percent(a, 1, 100)?;
            let (service, now, max) = state::brightness().await?;
            let before = (100. * now as f64 / max as f64).round() as i32;
            if let Some(service) = service {
                let value = (max as f64 * p as f64 / 100.).round().max(1.) as i32;
                service
                    .call::<_, _, ()>("setBrightness", &(value,))
                    .await
                    .map_err(unavailable)?;
            } else {
                read_command("brightnessctl", &["set", &format!("{p}%")]).await?;
            }
            remember(
                record,
                "brightness",
                &format!("Screen brightness set to {p}%."),
                json!({"percent":before.max(1)}),
            )
        }
        "set_radio" => {
            let on = boolean(a, "enabled")?;
            let radio = text(a, "radio")?;
            let state = if on { "on" } else { "off" };
            let label = match radio {
                "wifi" => {
                    read_command("nmcli", &["radio", "wifi", state]).await?;
                    "Wi-Fi"
                }
                "bluetooth" => {
                    read_command("bluetoothctl", &["power", state]).await?;
                    "Bluetooth"
                }
                _ => return Err(Fault::invalid("Choose Wi-Fi or Bluetooth.")),
            };
            format!("{label} turned {state}.")
        }
        "session_action" => session(text(a, "action")?).await?,
        "do_not_disturb" => dnd(a).await?,
        "set_night_light" => {
            let on = boolean(a, "enabled")?;
            let old = state::item("night_light").await?["on"] == true;
            if bus::desktop("GNOME") {
                read_command(
                    "gsettings",
                    &[
                        "set",
                        state::NIGHT_SCHEMA,
                        "night-light-enabled",
                        &on.to_string(),
                    ],
                )
                .await?;
            } else {
                let write = |enabled: bool| async move {
                    read_command(
                        "kwriteconfig6",
                        &[
                            "--file",
                            "kwinrc",
                            "--group",
                            "NightColor",
                            "--key",
                            "Active",
                            &enabled.to_string(),
                        ],
                    )
                    .await
                };
                let compositor = bus::proxy("org.kde.KWin", "/KWin", "org.kde.KWin").await?;
                write(on).await?;
                if let Err(e) = compositor.call::<_, _, ()>("reconfigure", &()).await {
                    let _ = write(old).await;
                    return Err(unavailable(e));
                }
            }
            remember(
                record && old != on,
                "night_light",
                if on {
                    "Night light is on."
                } else {
                    "Night light is off."
                },
                json!({"enabled":old}),
            )
        }
        "set_power_profile" => {
            let profile = text(a, "profile")?;
            if !matches!(profile, "power-saver" | "balanced" | "performance") {
                return Err(Fault::invalid("Choose a supported power profile."));
            }
            let before = read_command("powerprofilesctl", &["get"]).await?;
            read_command("powerprofilesctl", &["set", profile]).await?;
            remember(
                record,
                "power_profile",
                &format!("Power profile set to {profile}."),
                json!({"profile":before}),
            )
        }
        "set_color_scheme" => {
            let wanted = text(a, "scheme")?;
            let (all, before) = state::schemes().await?;
            let matched = all
                .iter()
                .find(|v| v.eq_ignore_ascii_case(wanted))
                .ok_or_else(|| Fault::invalid("Choose an installed colour scheme."))?;
            if matched == &before {
                return Ok(format!("The colour scheme is already {before}."));
            }
            if bus::desktop("GNOME") {
                read_command(
                    "gsettings",
                    &[
                        "set",
                        state::COLOR_SCHEMA,
                        "color-scheme",
                        match matched.as_str() {
                            "BreezeDark" => "prefer-dark",
                            "BreezeLight" => "prefer-light",
                            _ => "default",
                        },
                    ],
                )
                .await?;
            } else {
                read_command("plasma-apply-colorscheme", &[matched]).await?;
            }
            remember(
                record && !before.is_empty(),
                "color_scheme",
                &format!("Colour scheme set to {matched}."),
                json!({"scheme":before}),
            )
        }
        "set_keyboard_layout" => {
            let wanted = text(a, "layout")?;
            let keys = state::item("keyboard").await?;
            let index = keys["layouts"]
                .as_array()
                .unwrap()
                .iter()
                .position(|v| {
                    ["name", "short"].iter().any(|k| {
                        v[k].as_str()
                            .is_some_and(|s| s.eq_ignore_ascii_case(wanted))
                    })
                })
                .ok_or_else(|| Fault::invalid("Choose a configured keyboard layout."))?;
            let ok: bool = state::keyboard()
                .await?
                .call("setLayout", &(index as u32,))
                .await
                .map_err(unavailable)?;
            if !ok {
                return Err(Fault::failed("Could not change the keyboard layout."));
            }
            format!("Keyboard layout switched to {wanted}.")
        }
        _ => return Err(Fault::invalid("Unknown desktop setting.")),
    })
}
