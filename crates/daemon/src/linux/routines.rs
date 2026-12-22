//! Saved routines: named requests the user runs by name, on a schedule, when a
//! folder changes, when a drive appears or when a network or battery condition
//! becomes true. Ported from Happy Bot KDE's `routines.py`, `routine_routes.py`
//! and `tools/routine_tools.py`.
//!
//! The `routines` settings group (validated in `happy_bot_core::settings`) is the
//! only source of truth. `sync` keeps one systemd user unit pair per enabled
//! trigger in `managed::dir()` in step with it (see `units`). A routine
//! created by the Python build is recognised by its identical text and not
//! rewritten. Right files are not enough, though: another program can stop a
//! timer and leave its files in place, and then an enabled routine never runs.
//! So `sync` also asks systemd about every trigger and switches on one that is
//! off. It runs once at daemon start and after every settings change that
//! alters `routines` (`preferences::route` and the routine tools). Calls block
//! on file I/O and `systemctl` and are serialised by one process-wide lock; run
//! them on the blocking pool. Problems are returned and logged, never fatal:
//! settings stay saved and the next sync retries. `check` reports the same
//! state for the setup check (`doctor`) and changes nothing.
//!
//! The ready-made morning briefing (`GET /routines/briefing`) is returned for the
//! Routines page to save like any other routine; nothing is saved here. The
//! system prompt lists every routine (`context::instructions`) so naming one runs it.
//! Session events are handled in `events` without installing extra units.
pub(super) mod events;
mod units;
use super::{
    Session,
    api::{Fault, Input, Result},
    managed,
};
use happy_bot_core::schema::{Config, Routine};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, sync::Mutex};
use units::Wanted;

pub(super) const NAMES: &[&str] = &["list_routines", "save_routine", "delete_routine"];
const KIND: &str = "routine";
/// How often a network or battery routine checks its condition (systemd calendar).
const CHECK_EVERY: &str = "*:0/2";
const BRIEFING_NAME: &str = "Morning briefing";
const BRIEFING_REQUEST: &str = "Give me my morning briefing: today's weather in {place}, what is on my calendar today, my reminders and to-dos due today, whether software updates are waiting, and the notifications from the last 12 hours. Keep it short, and skip any part you cannot check.";
static SYNC: Mutex<()> = Mutex::new(());

fn ident(name: &str, trigger: &str) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let slug = if slug.is_empty() {
        "routine".into()
    } else {
        slug
    };
    let digest = super::store::hex(&units::sha1(name.as_bytes()));
    format!("{slug}-{}-{trigger}", &digest[..6])
}
/// Unit name to what it runs, for every enabled trigger that needs a unit.
fn desired(routines: &BTreeMap<String, Routine>, launcher: &str) -> BTreeMap<String, Wanted> {
    let mut wanted = BTreeMap::new();
    for (name, r) in routines.iter().filter(|(_, r)| r.enabled) {
        let command: Vec<String> = [
            launcher,
            "ask",
            "--background",
            "--notify",
            "--",
            &r.request,
        ]
        .map(String::from)
        .into();
        let description = format!("Assistant routine: {name}");
        let mut add = |trigger: &str, kind: &'static str, value: String, command: Vec<String>| {
            wanted.insert(
                units::unit_name(KIND, &ident(name, trigger)),
                Wanted {
                    description: description.clone(),
                    command,
                    trigger: kind,
                    value,
                },
            );
        };
        if !r.schedule.is_empty() {
            add("schedule", "timer", r.schedule.clone(), command.clone());
        }
        if !r.watch_folder.is_empty() {
            add("watch", "path", r.watch_folder.clone(), command.clone());
        }
        if !r.drive_label.is_empty() {
            let device = units::device_unit(&format!("/dev/disk/by-label/{}", r.drive_label));
            add("drive", "device", device, command.clone());
        }
        let battery = r.battery_below.to_string();
        for (kind, value) in [
            ("network", r.on_network.as_str()),
            ("battery", battery.as_str()),
        ] {
            if !value.is_empty() && value != "0" {
                let check = [
                    launcher,
                    "routine-check",
                    "--kind",
                    kind,
                    "--value",
                    value,
                    "--",
                    name,
                ]
                .map(String::from)
                .into();
                add(kind, "timer", CHECK_EVERY.into(), check);
            }
        }
    }
    wanted
}
/// An incomplete activation survives a daemon restart. Store only the unit
/// names (never the requests). A failed removal keeps its pair for retry.
const RETRY: &str = ".happy-bot-routine-retry.json";

fn disable(paths: &[std::path::PathBuf]) -> std::result::Result<(), String> {
    for path in paths {
        let file = path
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or_default();
        let (ok, message) = if file.ends_with(".timer") || file.ends_with(".path") {
            units::systemctl(&["disable", "--now", file])
        } else if file.ends_with(".service") && paths.len() == 1 {
            units::systemctl(&["disable", file])
        } else {
            continue;
        };
        if !ok {
            return Err(format!("Could not disable {file}. {message}"));
        }
    }
    units::remove(paths)
}

/// The unit that starts a routine: a drive's service is started by the drive
/// itself, every other trigger has a file of its own.
fn trigger_file(name: &str, trigger: &str) -> String {
    let ext = if trigger == "device" {
        "service"
    } else {
        trigger
    };
    format!("{name}.{ext}")
}
/// Whether systemd will start the routine: its trigger is enabled for the next
/// login and, except for a drive's service, waiting now.
fn switched_on(name: &str, trigger: &str) -> bool {
    let unit = trigger_file(name, trigger);
    units::systemctl(&["is-enabled", "--quiet", &unit]).0
        && (trigger == "device" || units::systemctl(&["is-active", "--quiet", &unit]).0)
}

/// Bring the units in `dir` in step with `routines`: their files, and whether
/// their triggers are on.
fn sync_in(routines: &BTreeMap<String, Routine>, dir: &Path, launcher: &str) -> Vec<String> {
    let _guard = SYNC.lock().unwrap_or_else(|e| e.into_inner());
    let mut problems = vec![];
    let existing = units::owned(dir, KIND);
    let wanted = desired(routines, launcher);
    let marker = dir.join(RETRY);
    let pending = super::store::json(&marker, Value::Null).unwrap_or(json!(true));
    let mut activate = BTreeMap::new();
    for (name, w) in &wanted {
        match units::render(name, w).and_then(|files| units::write(dir, &files)) {
            Ok(changed) => {
                let due = changed || pending == true || pending.get(name).is_some();
                if due || !switched_on(name, w.trigger) {
                    if !due {
                        eprintln!(
                            "Routines: {name} is off although its routine is on. Switching it on."
                        );
                    }
                    activate.insert(name, w.trigger);
                }
            }
            Err(e) => problems.push(format!("Routine units could not be written. {e}")),
        }
    }
    let removed = existing
        .iter()
        .filter(|(name, _)| !wanted.contains_key(*name))
        .collect::<Vec<_>>();
    if activate.is_empty() && removed.is_empty() && pending.is_null() {
        return problems;
    }
    if super::store::save(&marker, &json!(activate)).is_err() {
        problems.push("Could not save the list of routines awaiting activation.".into());
    }
    for (_, paths) in removed {
        if let Err(e) = disable(paths) {
            problems.push(e);
        }
    }
    let (ok, message) = units::systemctl(&["daemon-reload"]);
    if !ok {
        problems.push(format!("Could not reload routine units. {message}"));
        return problems;
    }
    for (name, trigger) in activate {
        let unit = trigger_file(name, trigger);
        let (ok, message) = if trigger == "device" {
            units::systemctl(&["enable", &unit])
        } else {
            let running =
                existing.contains_key(name) && units::systemctl(&["is-active", "--quiet", &unit]).0;
            let enabled = units::systemctl(&["enable", "--now", &unit]);
            if enabled.0 && running {
                // enable --now leaves an already-running timer on its old schedule.
                units::systemctl(&["restart", &unit])
            } else {
                enabled
            }
        };
        if !ok {
            problems.push(format!("Could not activate routine {name}. {message}"));
        }
    }
    if problems.is_empty() && std::fs::remove_file(&marker).is_err() {
        problems.push("Could not clear the saved routine activation status.".into());
    }
    problems
}

/// Whether every enabled routine will run, for the setup check. `None` when
/// there is nothing to check.
pub(super) fn check(c: &Config) -> Option<std::result::Result<String, String>> {
    let dir = managed::dir();
    let desired = desired(&c.routines, &units::launcher());
    let existing = units::owned(&dir, KIND);
    if desired.is_empty() && existing.is_empty() && !dir.join(RETRY).exists() {
        return None;
    }
    let mut issues = vec![];
    for (name, wanted) in &desired {
        if !units::render(name, wanted).is_ok_and(|files| units::matches(&dir, &files)) {
            issues.push(format!("{name} is missing or out of date."));
            continue;
        }
        if !switched_on(name, wanted.trigger) {
            let file = trigger_file(name, wanted.trigger);
            issues.push(format!("{file} is disabled or inactive."));
        }
    }
    for name in existing.keys().filter(|n| !desired.contains_key(*n)) {
        issues.push(format!("{name} is still installed."));
    }
    if dir.join(RETRY).exists() {
        issues.push("The last routine update is incomplete.".into());
    }
    Some(if issues.is_empty() {
        Ok(format!(
            "{} scheduled triggers installed and enabled.",
            desired.len()
        ))
    } else {
        Err(issues.join(" "))
    })
}

/// Sync the user's real unit directory with `config`; problems are also logged.
pub(super) fn sync(config: &Config) -> Vec<String> {
    events::CHANGED.notify_one();
    let problems = sync_in(&config.routines, &managed::dir(), &units::launcher());
    for p in &problems {
        eprintln!("Routines: {p}");
    }
    problems
}
fn describe(name: &str, r: &Routine) -> String {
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
    let timing = if when.is_empty() {
        "only when asked".into()
    } else {
        when.join(" and ")
    };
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
    fn identifiers_match_the_reference() {
        assert_eq!(
            ident("Theresa gift reminder", "schedule"),
            "theresa-gift-reminder-4f4d78-schedule"
        );
        assert_eq!(&ident("!!!", "watch")[..8], "routine-");
    }
    /// The live unit pair created by the Python build must be recognised unchanged.
    #[test]
    fn python_units_are_byte_identical_and_not_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let name = "happy-bot-routine-theresa-gift-reminder-4f4d78-schedule";
        let request = "Notify Ken to buy Theresa a birthday gift (her birthday is October 1)";
        let service = format!(
            "[Unit]\nDescription=Assistant routine: Theresa gift reminder\nX-HappyBot=yes\n\n[Service]\nType=oneshot\nExecStart=\"/home/ken/.local/bin/happy-bot\" \"ask\" \"--background\" \"--notify\" \"--\" \"{request}\"\n"
        );
        let timer = "[Unit]\nDescription=Assistant routine: Theresa gift reminder\nX-HappyBot=yes\n\n[Timer]\nOnCalendar=09-10 09:10\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n";
        std::fs::write(dir.path().join(format!("{name}.service")), &service).unwrap();
        std::fs::write(dir.path().join(format!("{name}.timer")), timer).unwrap();
        let mut all = BTreeMap::new();
        all.insert(
            "Theresa gift reminder".to_owned(),
            routine(request, "09-10 09:10"),
        );
        let wanted = desired(&all, "/home/ken/.local/bin/happy-bot");
        let files = units::render(name, &wanted[name]).unwrap();
        assert_eq!(files[&format!("{name}.service")], service);
        assert_eq!(files[&format!("{name}.timer")], timer);
        // `sync_in` would ask the real user manager about these units. The
        // contract tests run it with a stand-in for `systemctl`.
        assert!(!units::write(dir.path(), &files).unwrap());
    }
    #[test]
    fn condition_and_drive_triggers() {
        let mut r = routine("Back up", "");
        r.drive_label = "Backup Disk".into();
        r.battery_below = 20;
        r.on_network = "Home".into();
        let mut all = BTreeMap::new();
        all.insert("Backup".to_owned(), r.clone());
        let wanted = desired(&all, "/bin/happy-bot");
        let kinds: Vec<_> = wanted
            .values()
            .map(|w| (w.trigger, w.value.as_str()))
            .collect();
        assert!(kinds.contains(&("device", "dev-disk-by\\x2dlabel-Backup\\x20Disk.device")));
        let battery = wanted
            .values()
            .find(|w| w.command.contains(&"battery".into()))
            .unwrap();
        assert_eq!(battery.value, CHECK_EVERY);
        assert_eq!(
            &battery.command[1..],
            [
                "routine-check",
                "--kind",
                "battery",
                "--value",
                "20",
                "--",
                "Backup"
            ]
        );
        r.enabled = false;
        all.insert("Backup".to_owned(), r);
        assert!(desired(&all, "/bin/happy-bot").is_empty());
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
