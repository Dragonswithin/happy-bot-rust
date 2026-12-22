//! Sound devices, per-application volume and the microphone, ported from
//! Happy Bot KDE `tools/media.py`.
//!
//! Devices and application streams come from `pactl --format=json`
//! (PipeWire's PulseAudio layer). The microphone is muted with `wpctl` like
//! the output volume in `controls`. Each change reads the result back:
//! `set_default_audio_device` checks `pactl get-default-*`,
//! `set_app_volume` re-reads the streams and `set_microphone_mute` reads
//! the source's mute state. Choosing a default records the previous one in
//! the undo journal (kind `default_device`), which `restore` reverses.
//! Monitor sources are outputs, never microphones, and are skipped.
use super::{Fault, Result, Value, checked, launch, probe, sentence, text};
use crate::session::undo;
use serde_json::json;

pub(super) const NAMES: &[&str] = &[
    "list_audio_devices",
    "set_default_audio_device",
    "set_app_volume",
    "set_microphone_mute",
];
const SOURCE: &str = "@DEFAULT_AUDIO_SOURCE@";

async fn pactl_json(kind: &str) -> Result<Vec<Value>> {
    let ran = launch("pactl", &["--format=json", "list", kind], &[], 10).await?;
    if !ran.ok {
        return Err(Fault::failed(sentence(
            Some(ran.stderr.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("pactl failed"),
        )));
    }
    let text = if ran.stdout.trim().is_empty() {
        "[]"
    } else {
        &ran.stdout
    };
    serde_json::from_str::<Vec<Value>>(text)
        .map_err(|_| Fault::failed("pactl did not return JSON; it may be too old."))
}
async fn default(kind: &str) -> String {
    probe("pactl", &[&format!("get-default-{kind}")], 5)
        .await
        .unwrap_or_default()
        .trim()
        .to_owned()
}
fn percent(entry: &Value) -> String {
    entry["volume"]
        .as_object()
        .and_then(|v| v.values().next())
        .and_then(|c| c["value_percent"].as_str())
        .unwrap_or("?")
        .to_owned()
}
fn name(v: &Value) -> &str {
    v["name"].as_str().unwrap_or_default()
}
fn microphones(devices: Vec<Value>) -> Vec<Value> {
    devices
        .into_iter()
        .filter(|d| !name(d).ends_with(".monitor"))
        .collect()
}
fn label(v: &Value) -> &str {
    v["description"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| name(v))
}
fn app(stream: &Value) -> &str {
    stream["properties"]["application.name"]
        .as_str()
        .unwrap_or("?")
}

async fn list() -> Result<String> {
    let mut lines = vec![];
    for (kind, title) in [("sink", "Outputs"), ("source", "Inputs")] {
        let current = default(kind).await;
        lines.push(format!("{title} (* is the default):"));
        let mut devices = pactl_json(&format!("{kind}s")).await?;
        if kind == "source" {
            devices = microphones(devices)
        }
        for d in &devices {
            lines.push(format!(
                " {} {}  [{}]  {}{}",
                if name(d) == current { "*" } else { " " },
                label(d),
                name(d),
                percent(d),
                if d["mute"] == true { ", muted" } else { "" }
            ))
        }
    }
    let streams = pactl_json("sink-inputs").await?;
    lines.push("Applications playing sound:".into());
    if streams.is_empty() {
        lines.push("  none".into())
    }
    for s in &streams {
        lines.push(format!(
            "  {}  (stream {})  {}{}",
            app(s),
            s["index"],
            percent(s),
            if s["mute"] == true { ", muted" } else { "" }
        ))
    }
    Ok(lines.join("\n"))
}

async fn match_device(kind: &str, wanted: &str) -> Result<Value> {
    let mut devices = pactl_json(&format!("{kind}s")).await?;
    if kind == "source" {
        devices = microphones(devices)
    }
    let lowered = wanted.to_lowercase();
    let exact: Vec<&Value> = devices.iter().filter(|d| name(d) == wanted).collect();
    let found = if exact.is_empty() {
        devices
            .iter()
            .filter(|d| {
                name(d).to_lowercase().contains(&lowered)
                    || d["description"]
                        .as_str()
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(&lowered)
            })
            .collect()
    } else {
        exact
    };
    if found.len() != 1 {
        let listing = devices
            .iter()
            .map(|d| {
                format!(
                    "{} [{}]",
                    d["description"].as_str().unwrap_or("None"),
                    name(d)
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        let problem = if found.is_empty() {
            "No device matches".to_owned()
        } else {
            format!("{} devices match", found.len())
        };
        return Err(Fault::invalid(format!(
            "{problem} '{wanted}'. Devices: {listing}"
        )));
    }
    Ok(found[0].clone())
}

async fn set_default(args: &Value) -> Result<String> {
    let kind = args["kind"].as_str().unwrap_or_default();
    let pa = match kind {
        "output" => "sink",
        "input" => "source",
        _ => return Err(Fault::invalid("'kind' must be 'output' or 'input'.")),
    };
    let wanted = args["device"].as_str().unwrap_or_default().trim();
    if wanted.is_empty() {
        return Err(Fault::invalid(
            "'device' is required: part of the device's name from list_audio_devices.",
        ));
    }
    let device = match_device(pa, wanted).await?;
    let previous = default(pa).await;
    checked("pactl", &[&format!("set-default-{pa}"), name(&device)], 5).await?;
    let now = default(pa).await;
    if now != name(&device) {
        return Err(Fault::failed(format!(
            "The default {kind} still reads {} after the change.",
            if now.is_empty() { "nothing" } else { &now }
        )));
    }
    let mut note = String::new();
    if !previous.is_empty()
        && previous != name(&device)
        && undo::record(
            "default_device",
            &format!("Changed the default {kind} from {previous}"),
            json!({"kind":pa,"name":previous}),
        )
        .is_err()
    {
        note = " Undo could not be saved.".into()
    }
    Ok(format!(
        "The default {kind} is now {}.{note}",
        label(&device)
    ))
}

fn matches_app(stream: &Value, wanted: &str) -> bool {
    let p = &stream["properties"];
    ["application.name", "application.process.binary"]
        .iter()
        .any(|k| {
            p[k].as_str()
                .unwrap_or_default()
                .to_lowercase()
                .contains(wanted)
        })
}
async fn app_volume(args: &Value) -> Result<String> {
    let wanted = args["application"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if wanted.is_empty() {
        return Err(Fault::invalid("'application' is required."));
    }
    let mute = &args["mute"];
    let wanted_percent = super::number(args, "percent", 0., 150.)?;
    if wanted_percent.is_none() && mute.is_null() {
        return Err(Fault::invalid(
            "Give 'percent' (0 to 150), 'mute', or both.",
        ));
    }
    let mute = match mute {
        Value::Null => None,
        Value::Bool(b) => Some(*b),
        _ => return Err(Fault::invalid("'mute' must be true or false.")),
    };
    let streams: Vec<Value> = pactl_json("sink-inputs")
        .await?
        .into_iter()
        .filter(|s| matches_app(s, &wanted))
        .collect();
    if streams.is_empty() {
        return Err(Fault::missing(format!(
            "No application named '{wanted}' is playing sound right now."
        )));
    }
    let level = wanted_percent.map(|p| p.trunc() as i64);
    for s in &streams {
        let index = s["index"].to_string();
        if let Some(p) = level {
            checked(
                "pactl",
                &["set-sink-input-volume", &index, &format!("{p}%")],
                5,
            )
            .await?;
        }
        if let Some(m) = mute {
            checked(
                "pactl",
                &["set-sink-input-mute", &index, if m { "1" } else { "0" }],
                5,
            )
            .await?;
        }
    }
    let after = pactl_json("sink-inputs").await?;
    for s in &streams {
        let now = after.iter().find(|v| v["index"] == s["index"]);
        let Some(now) = now else { continue };
        let volume_ok = level.is_none_or(|p| percent_value(now) == Some(p));
        let mute_ok = mute.is_none_or(|m| now["mute"] == m);
        if !volume_ok || !mute_ok {
            return Err(Fault::failed(format!(
                "{} reads {}{} after the change.",
                app(now),
                percent(now),
                if now["mute"] == true { ", muted" } else { "" }
            )));
        }
    }
    let name = streams[0]["properties"]["application.name"]
        .as_str()
        .unwrap_or(&wanted);
    Ok(format!(
        "Set {name}{}{}.",
        level.map(|p| format!(" to {p}%")).unwrap_or_default(),
        match mute {
            None => "",
            Some(true) => ", muted",
            Some(false) => ", unmuted",
        }
    ))
}
fn percent_value(entry: &Value) -> Option<i64> {
    percent(entry)
        .trim()
        .trim_end_matches('%')
        .trim()
        .parse()
        .ok()
}

async fn microphone(args: &Value) -> Result<String> {
    let value = match &args["mute"] {
        Value::Bool(true) => "1",
        Value::Bool(false) => "0",
        Value::String(s) => match s.trim().to_lowercase().as_str() {
            "toggle" => "toggle",
            "true" => "1",
            "false" => "0",
            _ => return Err(Fault::invalid("'mute' must be true, false or \"toggle\".")),
        },
        _ => return Err(Fault::invalid("'mute' must be true, false or \"toggle\".")),
    };
    let ran = launch("wpctl", &["set-mute", SOURCE, value], &[], 5).await?;
    if !ran.ok {
        return Err(Fault::failed(sentence(
            Some(ran.stderr.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("wpctl failed"),
        )));
    }
    let state = probe("wpctl", &["get-volume", SOURCE], 5)
        .await
        .filter(|s| {
            s.split_once("Volume:")
                .is_some_and(|(_, v)| v.trim_start().starts_with(|c: char| c.is_ascii_digit()))
        });
    Ok(match state {
        None => {
            "Sent the microphone command. Its resulting mute state could not be verified.".into()
        }
        Some(s) => format!(
            "The microphone is now {}",
            if s.contains("MUTED") { "muted." } else { "on." }
        ),
    })
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "list_audio_devices" => list().await,
        "set_default_audio_device" => set_default(args).await,
        "set_app_volume" => app_volume(args).await,
        _ => microphone(args).await,
    }
}
pub(super) async fn restore(data: &Value) -> Result<String> {
    let kind = data["kind"].as_str().unwrap_or_default();
    if !matches!(kind, "sink" | "source") {
        return Err(Fault::invalid("Unknown change."));
    }
    let device = text(data, "name")?;
    checked("pactl", &[&format!("set-default-{kind}"), device], 30).await?;
    if default(kind).await != device {
        return Err(Fault::failed(
            "The previous sound device could not be restored.",
        ));
    }
    Ok(format!(
        "The default sound {} is {device} again.",
        if kind == "sink" { "output" } else { "input" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stream_fields() {
        let s = json!({"index":7,"mute":false,"volume":{"front-left":{"value_percent":"40%"}},
            "properties":{"application.name":"Firefox","application.process.binary":"firefox-bin"}});
        assert_eq!(percent(&s), "40%");
        assert_eq!(percent_value(&s), Some(40));
        assert!(matches_app(&s, "fire") && matches_app(&s, "bin") && !matches_app(&s, "vlc"));
        assert_eq!(app(&json!({})), "?");
        assert_eq!(percent(&json!({})), "?");
        let mics = microphones(vec![json!({"name":"a.monitor"}), json!({"name":"mic"})]);
        assert_eq!(mics.len(), 1);
    }
}
