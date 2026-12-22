//! Have systemd start the routines: timers, watched folders and drives.
//!
//! `sync` keeps one user unit pair per enabled trigger in `managed::dir()` in
//! step with the `routines` settings (see `units`). A routine created by the
//! Python build is recognised by its identical text and not rewritten. Right
//! files are not enough, though: another program can stop a timer and leave its
//! files in place, and then an enabled routine never runs. So `sync` also asks
//! systemd about every trigger and switches on one that is off.
//!
//! Calls block on file I/O and `systemctl` and are serialised by one
//! process-wide lock; run them on the blocking pool. Problems are returned and
//! logged, never fatal: settings stay saved and the next sync retries. `check`
//! reports the same state and changes nothing.
use super::{
    events,
    units::{self, Wanted},
};
use crate::session::{managed, store};
use happy_bot_core::schema::{Config, Routine};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, sync::Mutex};

const KIND: &str = "routine";
/// How often a network or battery routine checks its condition (systemd calendar).
const CHECK_EVERY: &str = "*:0/2";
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
    let digest = store::hex(&units::sha1(name.as_bytes()));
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
    let pending = store::json(&marker, Value::Null).unwrap_or(json!(true));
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
    if store::save(&marker, &json!(activate)).is_err() {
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
pub(in crate::session) fn check(c: &Config) -> Option<std::result::Result<String, String>> {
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
pub(in crate::session) fn sync(config: &Config) -> Vec<String> {
    events::CHANGED.notify_one();
    let problems = sync_in(&config.routines, &managed::dir(), &units::launcher());
    for p in &problems {
        eprintln!("Routines: {p}");
    }
    problems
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
}
