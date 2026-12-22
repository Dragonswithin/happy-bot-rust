//! Mice, touchpads and key repeat, ported from Happy Bot KDE
//! `tools/appearance.py`.
//!
//! Mice and touchpads are KWin's input devices on the shared session bus
//! (`/org/kde/KWin/InputDevice`). `set_input_device` sets each requested
//! property live, as the Mouse and Touchpad pages do, and reads it back.
//! Key repeat is written to `kcminputrc` with `kwriteconfig6`, read back
//! with `kreadconfig6`, and KWin is asked to reconfigure; an unreachable
//! KWin fails the tool after the file was written, as in the reference.
use super::{Fault, Result, Value, checked, kde, number, variant};
use crate::session::bus;
use std::collections::BTreeMap;

pub(super) const NAMES: &[&str] = &["input_devices", "set_input_device", "set_key_repeat"];

const MANAGER: &str = "/org/kde/KWin/InputDevice";
const DEVICE: &str = "org.kde.KWin.InputDevice";
async fn properties(path: &str, interface: &str) -> Result<Value> {
    let all: BTreeMap<String, zbus::zvariant::OwnedValue> =
        bus::proxy("org.kde.KWin", path, "org.freedesktop.DBus.Properties")
            .await?
            .call("GetAll", &(interface,))
            .await
            .map_err(bus::unavailable)?;
    Ok(Value::Object(
        all.iter().map(|(k, v)| (k.clone(), variant(v))).collect(),
    ))
}
async fn devices() -> Result<Vec<Value>> {
    let unavailable = |_| Fault::new("unavailable", "Input devices are not available here.");
    let manager = properties(MANAGER, "org.kde.KWin.InputDeviceManager")
        .await
        .map_err(unavailable)?;
    let mut found = vec![];
    for sys in manager["devicesSysNames"].as_array().into_iter().flatten() {
        let Some(sys) = sys.as_str() else { continue };
        let Ok(mut state) = properties(&format!("{MANAGER}/{sys}"), DEVICE).await else {
            continue;
        };
        if state["pointer"] == true || state["touchpad"] == true {
            state["sysname"] = sys.into();
            found.push(state)
        }
    }
    Ok(found)
}
fn kind(d: &Value) -> &'static str {
    if d["touchpad"] == true {
        "touchpad"
    } else {
        "mouse"
    }
}
fn label(d: &Value) -> &str {
    d["name"]
        .as_str()
        .unwrap_or_else(|| d["sysname"].as_str().unwrap_or_default())
}
fn describe(found: &[Value]) -> String {
    let lines: Vec<String> = found
        .iter()
        .map(|d| {
            let mut extra = vec![format!(
                "speed {:+.1}",
                d["pointerAcceleration"].as_f64().unwrap_or_default()
            )];
            if let Some(b) = d["naturalScroll"].as_bool() {
                extra.push(format!(
                    "natural scrolling {}",
                    if b { "on" } else { "off" }
                ))
            }
            if d["touchpad"] == true
                && let Some(b) = d["tapToClick"].as_bool()
            {
                extra.push(format!("tap to click {}", if b { "on" } else { "off" }))
            }
            format!("{} ({}): {}", label(d), kind(d), extra.join(", "))
        })
        .collect();
    if lines.is_empty() {
        "No mouse or touchpad was found.".into()
    } else {
        lines.join("\n")
    }
}
const FIELDS: &[(&str, &str)] = &[
    ("tap_to_click", "tapToClick"),
    ("natural_scroll", "naturalScroll"),
    ("pointer_speed", "pointerAcceleration"),
];
fn chosen<'a>(found: &'a [Value], wanted: &str) -> Vec<&'a Value> {
    let mut chosen: Vec<&Value> = if matches!(wanted, "touchpad" | "mouse") {
        found.iter().filter(|d| kind(d) == wanted).collect()
    } else {
        found
            .iter()
            .filter(|d| {
                !wanted.is_empty()
                    && d["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(wanted)
            })
            .collect()
    };
    if chosen.is_empty() {
        chosen = found
            .iter()
            .filter(|d| {
                let n = label(d).trim().to_lowercase();
                wanted == format!("{n} {}", kind(d)) || wanted == format!("{n} ({})", kind(d))
            })
            .collect()
    }
    chosen
}
async fn set_input(args: &Value) -> Result<String> {
    let wanted = args["device"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let found = devices().await?;
    let targets = chosen(&found, &wanted);
    if targets.is_empty() {
        return Err(Fault::missing(format!(
            "No matching device. {}",
            describe(&found)
        )));
    }
    let changes: Vec<(&str, &str, &Value)> = FIELDS
        .iter()
        .filter(|(k, _)| !args[*k].is_null())
        .map(|(k, p)| (*k, *p, &args[*k]))
        .collect();
    if changes.is_empty() {
        return Err(Fault::invalid(
            "Give at least one of tap_to_click, natural_scroll, pointer_speed.",
        ));
    }
    if number(args, "pointer_speed", -1., 1.).is_err() {
        return Err(Fault::invalid(
            "'pointer_speed' must be a number from -1 (slowest) to 1 (fastest).",
        ));
    }
    for key in ["tap_to_click", "natural_scroll"] {
        if !args[key].is_null() && !args[key].is_boolean() {
            return Err(Fault::invalid(format!("'{key}' must be true or false.")));
        }
    }
    for d in &targets {
        let path = format!("{MANAGER}/{}", d["sysname"].as_str().unwrap_or_default());
        let setter = bus::proxy("org.kde.KWin", &path, "org.freedesktop.DBus.Properties").await?;
        for (_, prop, value) in &changes {
            if d.get(*prop).is_none() {
                continue;
            }
            let v = match value {
                Value::Bool(b) => zbus::zvariant::Value::from(*b),
                v => zbus::zvariant::Value::from(v.as_f64().unwrap_or_default()),
            };
            setter
                .call::<_, _, ()>("Set", &(DEVICE, *prop, v))
                .await
                .map_err(bus::unavailable)?;
        }
        let now = properties(&path, DEVICE).await?;
        for (_, prop, value) in &changes {
            if d.get(*prop).is_none() {
                continue;
            }
            let same = match value {
                Value::Bool(_) => now[*prop] == **value,
                v => {
                    (now[*prop].as_f64().unwrap_or(f64::NAN) - v.as_f64().unwrap_or_default()).abs()
                        < 0.01
                }
            };
            if !same {
                return Err(Fault::failed(format!(
                    "KWin answered, but {} still reads {prop} {}.",
                    label(d),
                    now[*prop]
                )));
            }
        }
    }
    Ok(format!(
        "Changed {}.",
        targets
            .iter()
            .map(|d| label(d))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}
async fn key_repeat(args: &Value) -> Result<String> {
    let delay = number(args, "delay_ms", 100., 2000.)?;
    let rate = number(args, "rate", 1., 100.)?;
    if delay.is_none() && rate.is_none() {
        return Err(Fault::invalid(
            "Give 'delay_ms' (100 to 2000), 'rate' (keys per second, 1 to 100), or both.",
        ));
    }
    for (key, value) in [("RepeatDelay", delay), ("RepeatRate", rate)] {
        if let Some(v) = value {
            let text = (v.round_ties_even() as i64).to_string();
            checked(
                "kwriteconfig6",
                &[
                    "--file",
                    "kcminputrc",
                    "--group",
                    "Keyboard",
                    "--key",
                    key,
                    &text,
                ],
                20,
            )
            .await?;
            if kde::read("kcminputrc", "Keyboard", key).await.as_deref() != Some(text.as_str()) {
                return Err(Fault::failed(format!(
                    "kwriteconfig6 answered, but {key} does not read {text}."
                )));
            }
        }
    }
    bus::proxy("org.kde.KWin", "/KWin", "org.kde.KWin")
        .await?
        .call::<_, _, ()>("reconfigure", &())
        .await
        .map_err(bus::unavailable)?;
    Ok(format!(
        "Key repeat updated{}{}.",
        delay
            .map(|d| format!(": delay {} ms", d.round_ties_even() as i64))
            .unwrap_or_default(),
        rate.map(|r| format!(", {} per second", r.round_ties_even() as i64))
            .unwrap_or_default()
    ))
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "input_devices" => Ok(describe(&devices().await?)),
        "set_input_device" => set_input(args).await,
        _ => key_repeat(args).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn device_choice_and_listing() {
        let found = vec![
            json!({"sysname":"event1","name":"Logi Mouse","pointer":true,"pointerAcceleration":0.2}),
            json!({"sysname":"event2","name":"Touch Pad","touchpad":true,"tapToClick":false,"naturalScroll":true}),
        ];
        assert_eq!(chosen(&found, "touchpad").len(), 1);
        assert_eq!(chosen(&found, "logi")[0]["sysname"], "event1");
        assert_eq!(
            chosen(&found, "touch pad (touchpad)")[0]["sysname"],
            "event2"
        );
        assert!(chosen(&found, "").is_empty());
        assert_eq!(
            describe(&found),
            "Logi Mouse (mouse): speed +0.2\nTouch Pad (touchpad): speed +0.0, natural scrolling on, tap to click off"
        );
    }
}
