//! Each row is optional. One absent device must not hide another.
use super::{Fault, Result, Value, bus, json, read_command};
use crate::session::bus::unavailable;
use std::time::Duration;
use zbus::Proxy;

pub(super) const SINK: &str = "@DEFAULT_AUDIO_SINK@";
pub(super) const NIGHT_SCHEMA: &str = "org.gnome.settings-daemon.plugins.color";
pub(super) const COLOR_SCHEMA: &str = "org.gnome.desktop.interface";
pub(super) async fn keyboard() -> Result<Proxy<'static>> {
    bus::running("org.kde.keyboard", "/Layouts", "org.kde.KeyboardLayouts").await
}
pub(super) async fn notifications() -> Result<Proxy<'static>> {
    bus::running(
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .await
}
pub(super) async fn brightness() -> Result<(Option<Proxy<'static>>, i32, i32)> {
    let service = bus::running(
        "org.kde.Solid.PowerManagement",
        "/org/kde/Solid/PowerManagement/Actions/BrightnessControl",
        "org.kde.Solid.PowerManagement.Actions.BrightnessControl",
    )
    .await;
    if let Ok(service) = service
        && let Ok(maximum) = service.call::<_, _, i32>("brightnessMax", &()).await
        && maximum > 0
    {
        return Ok((
            Some(service.clone()),
            service.call("brightness", &()).await.map_err(unavailable)?,
            maximum,
        ));
    }
    let max = read_command("brightnessctl", &["max"])
        .await?
        .parse()
        .ok()
        .filter(|v: &i32| *v > 0)
        .ok_or_else(missing)?;
    let now = read_command("brightnessctl", &["get"])
        .await?
        .parse()
        .map_err(|_| missing())?;
    Ok((None, now, max))
}
/// Whether the desktop's lock screen is up. None when no desktop can say.
pub(in crate::session) async fn locked() -> Option<bool> {
    let service = "org.freedesktop.ScreenSaver";
    let ask = async {
        bus::running(service, "/ScreenSaver", service)
            .await
            .ok()?
            .call::<_, _, bool>("GetActive", &())
            .await
            .ok()
    };
    tokio::time::timeout(Duration::from_secs(2), ask)
        .await
        .ok()?
}
fn missing() -> Fault {
    Fault::new("unavailable", "This device or setting is unavailable.")
}
fn fields(text: &str, field: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim() == field)
        .map(|(_, v)| v.trim().to_owned())
}
pub(super) async fn schemes() -> Result<(Vec<String>, String)> {
    if bus::desktop("GNOME") {
        let v = read_command("gsettings", &["get", COLOR_SCHEMA, "color-scheme"]).await?;
        return Ok((
            vec!["BreezeDark".into(), "BreezeLight".into(), "Default".into()],
            match v.trim_matches('\'') {
                "prefer-dark" => "BreezeDark",
                "prefer-light" => "BreezeLight",
                _ => "Default",
            }
            .into(),
        ));
    }
    let mut all = Vec::new();
    let mut current = String::new();
    for line in read_command("plasma-apply-colorscheme", &["--list-schemes"])
        .await?
        .lines()
    {
        if let Some(rest) = line.trim().strip_prefix('*')
            && let Some(s) = rest.split_whitespace().next()
            && !s.starts_with('-')
        {
            if rest.contains("current") {
                current = s.to_owned()
            }
            all.push(s.to_owned())
        }
    }
    Ok((all, current))
}
pub(super) async fn item(key: &str) -> Result {
    Ok(match key {
        "volume" => {
            let line = read_command("wpctl", &["get-volume", SINK]).await?;
            let p = line
                .split_whitespace()
                .find_map(|s| s.parse::<f64>().ok())
                .filter(|n| n.is_finite() && *n >= 0.)
                .ok_or_else(missing)?;
            json!({"percent":(p*100.).round_ties_even() as i32,"muted":line.contains("MUTED")})
        }
        "brightness" => {
            let (_, now, max) = brightness().await?;
            json!({"percent":(now as f64*100./max as f64).round() as i32})
        }
        "wifi" => {
            let on = read_command("nmcli", &["-t", "-f", "WIFI", "radio"]).await? == "enabled";
            let network = read_command(
                "nmcli",
                &["-t", "-f", "NAME,TYPE", "connection", "show", "--active"],
            )
            .await
            .unwrap_or_default()
            .lines()
            .find_map(|line| line.strip_suffix(":802-11-wireless"))
            .unwrap_or("")
            .replace("\\:", ":");
            json!({"on":on,"network":network})
        }
        "bluetooth" => {
            let shown = read_command("bluetoothctl", &["show"]).await?;
            json!({"on":fields(&shown,"Powered").ok_or_else(missing)?=="yes"})
        }
        "dnd" => {
            let on = notifications()
                .await?
                .get_property::<bool>("Inhibited")
                .await
                .map_err(unavailable)?;
            json!({"on":on})
        }
        "night_light" => {
            let enabled = if bus::desktop("GNOME") {
                read_command("gsettings", &["get", NIGHT_SCHEMA, "night-light-enabled"]).await?
                    == "true"
            } else {
                bus::running(
                    "org.kde.KWin",
                    "/org/kde/KWin/NightLight",
                    "org.kde.KWin.NightLight",
                )
                .await?
                .get_property::<bool>("enabled")
                .await
                .map_err(unavailable)?
            };
            json!({"on":enabled})
        }
        "power_profile" => {
            let current = read_command("powerprofilesctl", &["get"]).await?;
            let options = read_command("powerprofilesctl", &["list"]).await?;
            let choices = options
                .lines()
                .filter_map(|s| s.trim().trim_start_matches('*').trim().strip_suffix(':'))
                .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_lowercase() || c == b'-'))
                .collect::<Vec<_>>();
            json!({"current":current,"choices":choices})
        }
        "keyboard" => {
            let k = keyboard().await?;
            let layouts: Vec<(String, String, String)> =
                k.call("getLayoutsList", &()).await.map_err(unavailable)?;
            let current: u32 = k.call("getLayout", &()).await.map_err(unavailable)?;
            let layouts=layouts.into_iter().map(|(code,variant,name)|json!({"name":name,"short":if variant.is_empty(){code}else{format!("{code}-{variant}")}})).collect::<Vec<_>>();
            json!({"current":current,"layouts":layouts})
        }
        "battery" => {
            let devices = read_command("upower", &["-e"]).await?;
            let path = devices
                .lines()
                .map(str::trim)
                .find(|l| l.starts_with("/org/freedesktop/UPower/devices/battery_"))
                .ok_or_else(missing)?;
            let data = read_command("upower", &["-i", path]).await?;
            let p = fields(&data, "percentage")
                .and_then(|s| s.trim_end_matches('%').parse::<f64>().ok())
                .map(|v| v.round() as i32);
            json!({"percent":p,"state":fields(&data,"state").unwrap_or_default()})
        }
        _ => return Err(missing()),
    })
}
pub(super) async fn read() -> Value {
    let mut out = json!({"ok":true});
    let keys = [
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
    let replies = futures_util::future::join_all(
        keys.map(|key| tokio::time::timeout(Duration::from_secs(3), item(key))),
    )
    .await;
    for (key, v) in keys.into_iter().zip(replies) {
        out[key] = v.ok().and_then(|x| x.ok()).unwrap_or_default();
    }
    out
}
