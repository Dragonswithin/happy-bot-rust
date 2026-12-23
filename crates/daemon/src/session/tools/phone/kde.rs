//! Phone tools through KDE Connect. Port of the KDE reference's `tools/phone.py`.
//!
//! Device state (name, type, pairing, reachability, battery) and the phone's notifications
//! are read from the KDE Connect daemon on the session bus (`org.kde.kdeconnect.daemon`,
//! objects under `/modules/kdeconnect/devices/<id>`); replies use its `sendReply` method.
//! Ringing, pinging, sharing and SMS go through `kdeconnect-cli`, run through `host`.
//!
//! A device is chosen by part of its name; without one, the only reachable paired phone is
//! used, and anything else fails with the reachable list. `list_phone_devices` lists every
//! paired device, reachable or not. When the bus does not answer, a device keeps its CLI name
//! and an unknown type, and notifications fall back to `kdeconnect-cli --list-notifications`.
//!
//! Risk comes from the catalogue: reading is `read`; ringing, pinging and sharing with the
//! user's own device are `change`; `send_sms` and `reply_to_phone_notification` are `danger`
//! because they message another person and cannot be taken back, so `tools::dispatch` always
//! asks with the exact arguments shown. A missing KDE Connect is reported per call. The
//! parent module decides which calls come here.
use super::super::{
    super::{api::Result, bus},
    apps, host,
};
use super::{Fault, Value};
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};
use zbus::zvariant::OwnedValue;

pub(super) const NAMES: &[&str] = &[
    "list_phone_devices",
    "ring_phone",
    "ping_device",
    "send_to_device",
    "phone_notifications",
    "reply_to_phone_notification",
    "send_sms",
];
const SERVICE: &str = "org.kde.kdeconnect.daemon";
const NOTIFICATIONS: &str = "org.kde.kdeconnect.device.notifications";
static DEVICE_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-fA-F_]{8,}$").unwrap());

#[derive(Clone, Debug, Default)]
struct Device {
    id: String,
    name: String,
    kind: String,
    paired: Option<bool>,
    battery: Option<String>,
    reachable: bool,
}

struct Notice {
    id: String,
    app: String,
    title: String,
    text: String,
    reply_id: String,
}

fn path(id: &str) -> String {
    format!("/modules/kdeconnect/devices/{id}")
}

async fn cli(args: &[&str], seconds: u64) -> Result<String> {
    if !host::installed("kdeconnect-cli") {
        return Err(Fault::failed(
            "KDE Connect is not installed (kdeconnect-cli is missing)",
        ));
    }
    let mut command = vec!["kdeconnect-cli"];
    command.extend_from_slice(args);
    let out = host::run(&command, seconds).await;
    if !out.ok {
        let why = if out.stderr.trim().is_empty() {
            out.stdout.trim()
        } else {
            out.stderr.trim()
        };
        return Err(Fault::failed(if why.is_empty() {
            "kdeconnect-cli failed".to_owned()
        } else {
            why.to_owned()
        }));
    }
    Ok(out.stdout)
}

async fn properties(object: &str, interface: &str) -> Option<HashMap<String, OwnedValue>> {
    let proxy = bus::proxy(SERVICE, object, "org.freedesktop.DBus.Properties")
        .await
        .ok()?;
    proxy.call("GetAll", &(interface,)).await.ok()
}

fn text(map: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    let value = map.get(key)?;
    String::try_from(value.try_clone().ok()?).ok()
}

fn flag(map: &HashMap<String, OwnedValue>, key: &str) -> Option<bool> {
    bool::try_from(map.get(key)?).ok()
}

fn number(map: &HashMap<String, OwnedValue>, key: &str) -> Option<i64> {
    let value = map.get(key)?;
    i32::try_from(value)
        .map(i64::from)
        .or_else(|_| i64::try_from(value))
        .or_else(|_| u32::try_from(value).map(i64::from))
        .ok()
}

async fn device_info(id: &str, listed: &str) -> Device {
    let mut device = Device {
        id: id.into(),
        name: id.into(),
        kind: "?".into(),
        ..Device::default()
    };
    if let Some(state) = properties(&path(id), "org.kde.kdeconnect.device").await {
        device.name = text(&state, "name").unwrap_or_else(|| id.into());
        device.kind = text(&state, "type").unwrap_or_else(|| "?".into());
        device.paired = flag(&state, "isPaired");
    }
    if let Some(battery) = properties(
        &format!("{}/battery", path(id)),
        "org.kde.kdeconnect.device.battery",
    )
    .await
        && flag(&battery, "hasBattery") == Some(true)
    {
        let charge = number(&battery, "charge").map_or("None".into(), |n| n.to_string());
        let charging = if flag(&battery, "isCharging") == Some(true) {
            ", charging"
        } else {
            ""
        };
        device.battery = Some(format!("{charge}%{charging}"));
    }
    if device.name == id {
        device.name = listed.into();
    }
    device
}

/// `(id, name)` rows of a `--id-name-only` listing with a plausible device ID.
fn rows(listing: &str) -> Vec<(String, String)> {
    listing
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let (id, name) = line.split_once(' ').unwrap_or((line, ""));
            DEVICE_ID
                .is_match(id)
                .then(|| (id.to_owned(), name.to_owned()))
        })
        .collect()
}

async fn available() -> Result<Vec<Device>> {
    let mut devices = Vec::new();
    for (id, name) in rows(&cli(&["--list-available", "--id-name-only"], 30).await?) {
        let mut device = device_info(&id, &name).await;
        device.reachable = true;
        devices.push(device);
    }
    Ok(devices)
}

async fn paired() -> Result<Vec<Device>> {
    let reachable: Vec<String> = available().await?.into_iter().map(|d| d.id).collect();
    let mut devices = Vec::new();
    for (id, name) in rows(&cli(&["--list-devices", "--id-name-only"], 30).await?) {
        let mut device = device_info(&id, &name).await;
        if device.paired == Some(false) {
            continue;
        }
        device.reachable = reachable.contains(&id);
        devices.push(device);
    }
    Ok(devices)
}

fn describe(device: &Device) -> String {
    let battery = device
        .battery
        .as_ref()
        .map_or(String::new(), |b| format!(", battery {b}"));
    format!("{} ({}{battery})", device.name, device.kind)
}

async fn choose(args: &Value) -> Result<Device> {
    let devices = available().await?;
    if devices.is_empty() {
        return Err(Fault::failed(
            "no paired device is reachable. Check that KDE Connect is running on the phone and both are on the \
             same network.",
        ));
    }
    let wanted = args["device"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let found: Vec<&Device> = devices
        .iter()
        .filter(|d| {
            if wanted.is_empty() {
                d.kind == "phone"
            } else {
                d.name.to_lowercase().contains(&wanted)
            }
        })
        .collect();
    if let [one] = found.as_slice() {
        return Ok((*one).clone());
    }
    let listing = devices.iter().map(describe).collect::<Vec<_>>().join(", ");
    let problem = match (found.is_empty(), wanted.is_empty()) {
        (true, false) => format!("no reachable device matches '{wanted}'"),
        (true, true) => "no reachable phone".into(),
        _ => format!("{} devices match", found.len()),
    };
    Err(Fault::failed(format!(
        "{problem}. Reachable: {listing}. Name one with 'device'."
    )))
}

async fn notifications(id: &str) -> zbus::Result<Vec<Notice>> {
    let base = format!("{}/notifications", path(id));
    let proxy = bus::proxy(SERVICE, &base, NOTIFICATIONS)
        .await
        .map_err(|e| zbus::Error::Failure(e.message))?;
    let ids: Vec<String> = proxy.call("activeNotifications", &()).await?;
    let mut found = Vec::new();
    for public in ids {
        // A notification dismissed on the phone meanwhile is skipped.
        let Some(item) = properties(
            &format!("{base}/{public}"),
            &format!("{NOTIFICATIONS}.notification"),
        )
        .await
        else {
            continue;
        };
        let get = |k: &str| text(&item, k).unwrap_or_default();
        let body = Some(get("text"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| get("ticker"));
        found.push(Notice {
            id: public,
            app: get("appName"),
            title: get("title"),
            text: body,
            reply_id: get("replyId"),
        });
    }
    Ok(found)
}

/// Every paired device, without the ones that `known` names.
pub(super) async fn list(known: &[String]) -> Result<String> {
    let mut devices = paired().await?;
    devices.retain(|d| !known.iter().any(|n| n.eq_ignore_ascii_case(&d.name)));
    if devices.is_empty() {
        return Ok("No device is paired with KDE Connect.".into());
    }
    let mut lines: Vec<String> = devices
        .iter()
        .map(|d| {
            format!(
                "{}: {}, KDE Connect ID {}",
                describe(d),
                if d.reachable { "reachable" } else { "offline" },
                d.id
            )
        })
        .collect();
    if !devices.iter().any(|d| d.reachable) {
        lines.push("No paired device is reachable.".into());
    }
    Ok(lines.join("\n"))
}

async fn send_to_device(args: &Value) -> Result<String> {
    let device = choose(args).await?;
    let text = args["text"].as_str().filter(|s| !s.is_empty());
    let location = args["file_or_url"].as_str().filter(|s| !s.is_empty());
    match (text, location) {
        (None, Some(raw)) => {
            static SCHEME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z]+://").unwrap());
            let location = if SCHEME.is_match(raw) {
                raw.to_owned()
            } else {
                let path = apps::expand(raw);
                if !path.exists() {
                    return Err(Fault::failed(format!("{} does not exist", path.display())));
                }
                path.to_string_lossy().into_owned()
            };
            cli(&["--device", &device.id, "--share", &location], 120).await?;
            Ok(format!("Sent {location} to {}.", device.name))
        }
        (Some(text), None) => {
            cli(&["--device", &device.id, "--share-text", text], 30).await?;
            Ok(format!("Sent the text to {}.", device.name))
        }
        _ => Err(Fault::failed("give exactly one of 'text' or 'file_or_url'")),
    }
}

async fn phone_notifications(args: &Value) -> Result<String> {
    let device = choose(args).await?;
    let found = match notifications(&device.id).await {
        Ok(found) => found,
        Err(_) => {
            let out = cli(&["--device", &device.id, "--list-notifications"], 30).await?;
            let out = out.trim();
            return Ok(if out.is_empty() {
                format!("{} shows no notifications.", device.name)
            } else {
                out.to_owned()
            });
        }
    };
    if found.is_empty() {
        return Ok(format!("{} shows no notifications.", device.name));
    }
    Ok(found
        .iter()
        .map(|n| {
            format!(
                "[{}] {}: {}{}{}",
                n.id,
                n.app,
                n.title,
                if n.text.is_empty() {
                    String::new()
                } else {
                    format!(": {}", n.text)
                },
                if n.reply_id.is_empty() {
                    ""
                } else {
                    " (can reply)"
                }
            )
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

async fn reply(args: &Value) -> Result<String> {
    let message = args["message"].as_str().unwrap_or_default().trim();
    if message.is_empty() {
        return Err(Fault::failed("'message' is required"));
    }
    let device = choose(args).await?;
    let wanted = args["id"].as_str().unwrap_or_default().trim();
    let found = notifications(&device.id)
        .await
        .map_err(|e| Fault::failed(format!("could not read the phone's notifications: {e}")))?;
    let Some(item) = found.into_iter().find(|n| n.id == wanted) else {
        return Err(Fault::failed(format!(
            "{} has no notification '{wanted}' now; use phone_notifications for the ids",
            device.name
        )));
    };
    if item.reply_id.is_empty() {
        return Err(Fault::failed(format!(
            "{}'s notification cannot be answered from the computer",
            item.app
        )));
    }
    let failed = |e: String| Fault::failed(format!("KDE Connect could not send the reply: {e}"));
    let proxy = bus::proxy(
        SERVICE,
        &format!("{}/notifications", path(&device.id)),
        NOTIFICATIONS,
    )
    .await
    .map_err(|e| failed(e.message))?;
    proxy
        .call::<_, _, ()>("sendReply", &(item.reply_id.as_str(), message))
        .await
        .map_err(|e| failed(e.to_string()))?;
    Ok(format!(
        "Replied to {} ({}) through {}.",
        item.app, item.title, device.name
    ))
}

async fn send_sms(args: &Value) -> Result<String> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\+?[0-9 ()-]{3,20}$").unwrap());
    let number = args["phone_number"].as_str().unwrap_or_default().trim();
    let message = args["message"].as_str().unwrap_or_default().trim();
    if !NUMBER.is_match(number) {
        return Err(Fault::failed("'phone_number' must be a phone number"));
    }
    if message.is_empty() {
        return Err(Fault::failed("'message' is required"));
    }
    let device = choose(args).await?;
    cli(
        &[
            "--device",
            &device.id,
            "--send-sms",
            message,
            "--destination",
            number,
        ],
        30,
    )
    .await?;
    Ok(format!("Sent the SMS to {number} through {}.", device.name))
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "ring_phone" => {
            let device = choose(args).await?;
            cli(&["--device", &device.id, "--ring"], 30).await?;
            Ok(format!("Ringing {}.", device.name))
        }
        "ping_device" => {
            let device = choose(args).await?;
            let message = args["message"].as_str().unwrap_or_default().trim();
            let mut command = vec!["--device", device.id.as_str()];
            if message.is_empty() {
                command.push("--ping");
            } else {
                command.extend(["--ping-msg", message]);
            }
            cli(&command, 30).await?;
            Ok(format!("Sent a ping to {}.", device.name))
        }
        "send_to_device" => send_to_device(args).await,
        "phone_notifications" => phone_notifications(args).await,
        "reply_to_phone_notification" => reply(args).await,
        "send_sms" => send_sms(args).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_keep_plausible_ids_only() {
        assert_eq!(
            rows("abcdef0123456789 Pixel 8\nnot-an-id Phone\n  1234abcd_ef  Tab\n"),
            [
                ("abcdef0123456789".to_owned(), "Pixel 8".to_owned()),
                ("1234abcd_ef".to_owned(), " Tab".to_owned())
            ]
        );
        let d = Device {
            name: "Pixel".into(),
            kind: "phone".into(),
            battery: Some("80%, charging".into()),
            ..Device::default()
        };
        assert_eq!(describe(&d), "Pixel (phone, battery 80%, charging)");
    }
}
