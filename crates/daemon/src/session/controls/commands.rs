//! Recognise only complete, unambiguous commands. Activation re-parses
//! the original words and never takes tool arguments from a search hit.
use super::{Value, json};
use regex::Regex;
use std::sync::LazyLock;

pub(super) struct Command {
    pub title: String,
    pub icon: &'static str,
    pub tool: &'static str,
    pub args: Value,
}
fn cmd(
    title: impl Into<String>,
    icon: &'static str,
    tool: &'static str,
    args: Value,
) -> Option<Command> {
    Some(Command {
        title: title.into(),
        icon,
        tool,
        args,
    })
}
fn minutes(text: &str) -> Option<u32> {
    static TIME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:([0-9]{1,2}) *h(?:ours?|rs?)?)? *(?:([0-9]{1,4}) *m(?:in(?:ute)?s?)?)?$")
            .unwrap()
    });
    let m = TIME.captures(text)?;
    let n = |i| {
        m.get(i)
            .and_then(|v| v.as_str().parse::<u32>().ok())
            .unwrap_or(0)
    };
    let total = n(1) * 60 + n(2);
    (1..=1440).contains(&total).then_some(total)
}
fn span(total: u32) -> String {
    [(total / 60, "hour"), (total % 60, "minute")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, u)| format!("{n} {u}{}", if n == 1 { "" } else { "s" }))
        .collect::<Vec<_>>()
        .join(" ")
}
pub(super) fn parse(text: &str) -> Option<Command> {
    static LEVEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:set )?(?:the )?(volume|(?:screen )?brightness) (?:to )?([0-9]{1,3}) ?%?$")
            .unwrap()
    });
    static COLOR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:switch to |turn on |use )?(dark|light) (?:mode|theme)$").unwrap()
    });
    static ALARM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:set )?(?:an )?alarm (?:at |for )?([01]?[0-9]|2[0-3]):([0-5][0-9])$")
            .unwrap()
    });
    static TIMER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:set )?(?:an? )?(?:timer (?:for )?(.+)|(.+) timer)$").unwrap()
    });
    let normalized = text
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let said = normalized.trim_end_matches(['.', '!']);
    if let Some(m) = LEVEL.captures(said) {
        let p = m[2].parse::<u32>().ok()?;
        return match &m[1] {
            "volume" if p <= 150 => cmd(
                format!("Set the volume to {p}%"),
                "audio-volume-medium",
                "set_volume",
                json!({"percent":p}),
            ),
            "brightness" | "screen brightness" if (1..=100).contains(&p) => cmd(
                format!("Set the screen brightness to {p}%"),
                "brightness-high",
                "set_brightness",
                json!({"percent":p}),
            ),
            _ => None,
        };
    }
    match said {
        "mute" | "mute sound" | "mute the sound" => {
            return cmd(
                "Mute the sound",
                "audio-volume-muted",
                "set_volume",
                json!({"mute":true}),
            );
        }
        "unmute" | "unmute sound" | "unmute the sound" => {
            return cmd(
                "Unmute the sound",
                "audio-volume-high",
                "set_volume",
                json!({"mute":false}),
            );
        }
        "lock" | "lock screen" | "lock the screen" | "lock computer" | "lock the computer" => {
            return cmd(
                "Lock the screen",
                "system-lock-screen",
                "session_action",
                json!({"action":"lock"}),
            );
        }
        _ => (),
    }
    if let Some(m) = COLOR.captures(said) {
        return cmd(
            format!("Switch to {} mode", &m[1]),
            "color-management",
            "set_color_scheme",
            json!({"scheme":if &m[1]=="dark"{"BreezeDark"}else{"BreezeLight"}}),
        );
    }
    let toggle = said.strip_prefix("turn ").unwrap_or(said);
    for state in ["on", "off"] {
        let device = toggle.strip_suffix(&format!(" {state}")).or_else(|| {
            said.strip_prefix(&format!("turn {state} "))
                .map(|v| v.strip_prefix("the ").unwrap_or(v))
        });
        let on = state == "on";
        match device {
            Some("night light" | "nightlight") => {
                return cmd(
                    format!("Turn night light {state}"),
                    if on {
                        "redshift-status-on"
                    } else {
                        "redshift-status-off"
                    },
                    "set_night_light",
                    json!({"enabled":on}),
                );
            }
            Some("wifi" | "wi-fi") => {
                return cmd(
                    format!("Turn Wi-Fi {state}"),
                    "network-wireless",
                    "set_radio",
                    json!({"radio":"wifi","enabled":on}),
                );
            }
            Some("bluetooth") => {
                return cmd(
                    format!("Turn Bluetooth {state}"),
                    "network-bluetooth",
                    "set_radio",
                    json!({"radio":"bluetooth","enabled":on}),
                );
            }
            _ => (),
        }
    }
    if let Some(m) = ALARM.captures(said) {
        let at = format!("{:02}:{}", m[1].parse::<u32>().ok()?, &m[2]);
        return cmd(
            format!("Set an alarm for {at}"),
            "appointment-soon",
            "set_reminder",
            json!({"text":format!("Your alarm for {at}"),"at":at,"kind":"alarm"}),
        );
    }
    if let Some(m) = TIMER.captures(said) {
        let n = minutes(m.get(1).or_else(|| m.get(2))?.as_str())?;
        return cmd(
            format!("Start a timer for {}", span(n)),
            "chronometer",
            "set_reminder",
            json!({"text":format!("Time is up: your timer for {}",span(n)),"in_minutes":n,"kind":"alarm"}),
        );
    }
    for prefix in ["dnd", "do not disturb"] {
        if let Some(rest) = said.strip_prefix(prefix) {
            let n = match rest {
                " off" => {
                    return cmd(
                        "Turn Do Not Disturb off",
                        "notifications",
                        "do_not_disturb",
                        json!({"off":true}),
                    );
                }
                "" | " on" => 60,
                v => minutes(v.strip_prefix(" for ").or_else(|| v.strip_prefix(' '))?)?,
            };
            return cmd(
                format!("Do Not Disturb for {}", span(n)),
                "notifications-disabled",
                "do_not_disturb",
                json!({"minutes":n}),
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_only() {
        for (q, t, expected) in [
            (
                "   Set the Volume to 30%!",
                "set_volume",
                json!({"percent":30}),
            ),
            (
                "timer 1h30m",
                "set_reminder",
                json!({"text":"Time is up: your timer for 1 hour 30 minutes","in_minutes":90,"kind":"alarm"}),
            ),
            (
                "10 minute timer",
                "set_reminder",
                json!({"text":"Time is up: your timer for 10 minutes","in_minutes":10,"kind":"alarm"}),
            ),
            (
                "turn off the Wi-Fi",
                "set_radio",
                json!({"radio":"wifi","enabled":false}),
            ),
            (
                "DND for 20 minutes",
                "do_not_disturb",
                json!({"minutes":20}),
            ),
            (
                "turn night light on",
                "set_night_light",
                json!({"enabled":true}),
            ),
            (
                "alarm 7:30",
                "set_reminder",
                json!({"text":"Your alarm for 07:30","at":"07:30","kind":"alarm"}),
            ),
        ] {
            let v = parse(q).unwrap();
            assert_eq!(v.tool, t);
            assert_eq!(v.args, expected)
        }
        for q in [
            "sleep",
            "timer",
            "timer 0h",
            "timer 25h",
            "locksmith",
            "volume 151",
            "brightness 0",
            "dnd5m",
            "lock && echo",
            "shutdown",
            "alarm 24:00",
            "mute the sound and brightness 50",
        ] {
            assert!(parse(q).is_none(), "{q}")
        }
    }
}
