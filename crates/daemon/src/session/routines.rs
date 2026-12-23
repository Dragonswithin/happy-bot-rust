//! Saved routines: named requests the user runs by name, on a schedule, when a
//! folder changes, when a drive appears or when a network or battery condition
//! becomes true. Ported from Happy Bot KDE's `routines.py`, `routine_routes.py`
//! and `tools/routine_tools.py`.
//!
//! The `routines` settings group (validated in `happy_bot_core::settings`) is the
//! only source of truth. `schedule` keeps what the system starts in step with
//! it: `sync` runs once at daemon start and after every settings change that
//! alters `routines` (`preferences::route` and the routine tools), and `check`
//! reports the same state for the setup check (`doctor`).
//!
//! The ready-made morning briefing (`GET /routines/briefing`) is returned for the
//! Routines page to save like any other routine; nothing is saved here. The
//! system prompt lists every routine (`context::instructions`) so naming one runs it.
//! Session events are handled in `events` without installing extra units.
//! Windows has no systemd: `keeper` starts everything there while the daemon runs.
#[cfg(any(windows, test))]
mod calendar;
#[cfg(target_os = "linux")]
pub(super) mod events;
#[cfg(any(windows, test))]
pub(super) mod keeper;
#[cfg(target_os = "linux")]
mod schedule;
#[cfg(target_os = "linux")]
mod units;
use super::{
    Session,
    api::{Fault, Input, Result},
};
use happy_bot_core::schema::{Config, Routine};
#[cfg(windows)]
pub(super) use keeper::{check, sync};
#[cfg(target_os = "linux")]
pub(super) use schedule::{check, sync};
use serde_json::{Value, json};

pub(super) const NAMES: &[&str] = &["list_routines", "save_routine", "delete_routine"];
const BRIEFING_NAME: &str = "Morning briefing";
const BRIEFING_REQUEST: &str = "Give me my morning briefing: today's weather in {place}, what is on my calendar today, my reminders and to-dos due today, whether software updates are waiting, and the notifications from the last 12 hours. Keep it short, and skip any part you cannot check.";
/// When a routine runs by itself, in words.
pub(super) fn timing(r: &Routine) -> String {
    let mut when = vec![];
    if !r.schedule.is_empty() {
        when.push(format!("on schedule '{}'", r.schedule));
    }
    if !r.watch_folder.is_empty() {
        when.push(format!("when {} changes", r.watch_folder));
    }
    if !r.drive_label.is_empty() {
        when.push(format!("when the drive {} is plugged in", r.drive_label));
    }
    if !r.on_network.is_empty() {
        when.push(format!("on joining the network {}", r.on_network));
    }
    if r.battery_below > 0 {
        when.push(format!("when the battery drops below {}%", r.battery_below));
    }
    if !r.on_device.is_empty() {
        when.push(format!(
            "when the Bluetooth device {} connects",
            r.on_device
        ));
    }
    if r.on_battery_power {
        when.push("on switching to battery power".into());
    }
    if !r.on_display.is_empty() {
        when.push(if r.on_display.eq_ignore_ascii_case("any") {
            "when a monitor is connected".into()
        } else {
            format!("when the monitor {} is connected", r.on_display)
        });
    }
    if r.at_login {
        when.push("at login".into());
    }
    if when.is_empty() {
        "only when asked".into()
    } else {
        when.join(" and ")
    }
}
/// Whether the morning briefing is one of the routines.
pub(super) fn is_briefing(c: &Config) -> bool {
    c.routines.keys().any(|n| n.starts_with(BRIEFING_NAME))
}
fn describe(name: &str, r: &Routine) -> String {
    let timing = timing(r);
    let paused = if r.enabled { "" } else { ", paused" };
    format!("{name} ({timing}{paused}): {}", r.request)
}
fn briefing(config: &Config, place: &str) -> Value {
    let place: String = place
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(100)
        .collect();
    let place = if place.is_empty() {
        "my town".into()
    } else {
        place
    };
    let mut name = BRIEFING_NAME.to_owned();
    let mut number = 2;
    while config.routines.contains_key(&name) {
        name = format!("{BRIEFING_NAME} {number}");
        number += 1;
    }
    let routine = Routine {
        request: BRIEFING_REQUEST.replace("{place}", &place),
        schedule: "*-*-* 07:30".into(),
        ..Routine::default()
    };
    json!({"ok":true,"name":name,"routine":routine})
}
pub(super) fn route(s: &Session, r: &Input) -> Result {
    Ok(briefing(&s.settings().value, r.arg("place")))
}
/// The routine tools; saving and deleting validate and store like the settings page.
pub(super) fn run(s: &Session, tool: &str, args: &Value) -> Result<String> {
    let config = s.settings();
    let routines = &config.value.routines;
    let name = args["name"].as_str().unwrap_or_default().trim().to_owned();
    match tool {
        "list_routines" => Ok(if routines.is_empty() {
            "No routines are saved.".into()
        } else {
            routines
                .iter()
                .map(|(n, r)| describe(n, r))
                .collect::<Vec<_>>()
                .join("\n")
        }),
        "save_routine" => {
            if name.is_empty() {
                return Err(Fault::invalid("'name' is required"));
            }
            let existing = routines.get(&name);
            let mut entry = existing.map_or_else(|| json!(Routine::default()), |r| json!(r));
            if existing.is_none() {
                entry["request"] = "".into();
            }
            for key in [
                "request",
                "schedule",
                "watch_folder",
                "drive_label",
                "on_network",
                "battery_below",
                "on_device",
                "on_battery_power",
                "on_display",
                "at_login",
                "enabled",
            ] {
                if let Some(v) = args.get(key).filter(|v| !v.is_null()) {
                    entry[key] = v.clone();
                }
            }
            let (saved, warning) = save(s, |all| {
                all.insert(name.clone(), entry);
            })?;
            let stored = saved
                .value
                .routines
                .get(name.trim())
                .ok_or_else(|| Fault::failed("The routine was not saved."))?;
            let verb = if existing.is_some() {
                "Updated"
            } else {
                "Saved"
            };
            Ok(format!(
                "{verb} the routine {}{warning}",
                describe(&name, stored)
            ))
        }
        "delete_routine" => {
            if !routines.contains_key(&name) {
                let saved = routines.keys().cloned().collect::<Vec<_>>().join(", ");
                let saved = if saved.is_empty() {
                    "none".into()
                } else {
                    saved
                };
                return Err(Fault::invalid(format!(
                    "there is no routine named '{name}'. Saved: {saved}"
                )));
            }
            let (_, warning) = save(s, |all| {
                all.remove(&name);
            })?;
            Ok(format!("Deleted the routine '{name}'.{warning}"))
        }
        _ => Err(Fault::invalid("Unknown routine action.")),
    }
}
fn save(
    s: &Session,
    edit: impl FnOnce(&mut serde_json::Map<String, Value>),
) -> Result<(std::sync::Arc<happy_bot_core::Settings>, String)> {
    let saved = s.profile().change(|doc| {
        super::tools::gate::before_commit()?;
        if !doc["routines"].is_object() {
            doc["routines"] = json!({});
        }
        edit(doc["routines"].as_object_mut().expect("object"));
        Ok(())
    })?;
    let warning = s.reconcile();
    Ok((
        saved,
        if warning.is_empty() {
            warning
        } else {
            format!(" {warning}")
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn routine(request: &str, schedule: &str) -> Routine {
        Routine {
            request: request.into(),
            schedule: schedule.into(),
            ..Routine::default()
        }
    }
    #[test]
    fn briefing_picks_a_free_name() {
        let mut c = Config::default();
        c.routines.insert(BRIEFING_NAME.into(), routine("x", ""));
        let b = briefing(&c, "  Saint   Paul ");
        assert_eq!(b["name"], "Morning briefing 2");
        assert!(
            b["routine"]["request"]
                .as_str()
                .unwrap()
                .contains("weather in Saint Paul,")
        );
        assert_eq!(b["routine"]["schedule"], "*-*-* 07:30");
        assert!(
            briefing(&Config::default(), "")["routine"]["request"]
                .as_str()
                .unwrap()
                .contains("in my town")
        );
        assert!(describe("x", &routine("Do", "daily")).starts_with("x (on schedule 'daily'): Do"));
    }
}
