//! Start routines from inside the daemon, for systems without systemd.
//!
//! On Linux `schedule` and `events` leave the waiting to systemd, UPower and
//! BlueZ. Windows has the Task Scheduler, but it cannot express every schedule,
//! shows a console window and keeps its entries after an uninstall. So `watch`
//! waits here for as long as the daemon runs, which starts at sign-in.
//!
//! A due routine goes through `happy-bot ask --background --notify`, as on
//! Linux: the answer comes as a notification, and what needs approval is left
//! out. A routine that still runs is not started again.
//!
//! - Schedules (`calendar`) that passed while the computer was off run once at
//!   the next start, however many times they passed.
//! - Networks and a low battery count when they become true, also since the
//!   last sign-in. Monitors, drives, Bluetooth devices and the change to
//!   battery count from the moment the daemon looks, every `LOOK`.
//! - A watched folder counts when it has been quiet for one `LOOK`. What
//!   changes while the routine itself runs does not count, or a routine that
//!   writes into its own folder would start itself again for ever.
//!
//! `Memory` is stored in `routines.json` before a routine starts, so an error
//! or a restart never repeats one. The settings stay the only source of truth;
//! `sync` only wakes `watch` and reports what cannot work.
use super::calendar::Calendar;
use chrono::{DateTime, Utc};
use happy_bot_core::schema::Routine;
#[cfg(windows)]
pub(in crate::session) use here::{check, sync, watch};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Routines = BTreeMap<String, Routine>;

/// What this computer is connected to. `None` where nobody asked.
#[derive(Clone, Default)]
struct Facts {
    /// Address and name of each monitor.
    displays: Option<BTreeMap<String, String>>,
    /// Labels of the drives.
    drives: Option<BTreeSet<String>>,
    /// Names of the Bluetooth devices.
    devices: Option<BTreeSet<String>>,
    networks: Option<BTreeSet<String>>,
    /// Percent while the computer runs on its battery.
    battery: Option<Option<u8>>,
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct Memory {
    /// The sign-in for which the routines at login ran.
    signed_in: Option<i64>,
    timers: BTreeMap<String, Timer>,
    /// The conditions that were true at the last look.
    held: BTreeSet<String>,
}
#[derive(Clone, Deserialize, PartialEq, Serialize)]
struct Timer {
    schedule: String,
    /// The next start is the first time after this one.
    after: DateTime<Utc>,
}

fn on(routines: &Routines) -> impl Iterator<Item = (&String, &Routine)> {
    routines.iter().filter(|(_, routine)| routine.enabled)
}
impl Memory {
    /// The routines whose time has come, and when the next one is due.
    fn times(
        &mut self,
        routines: &Routines,
        now: DateTime<Utc>,
    ) -> (Vec<String>, Option<DateTime<Utc>>) {
        let mut due = Vec::new();
        let mut soonest = None;
        let mut timers = BTreeMap::new();
        for (name, routine) in on(routines) {
            let Some(calendar) = Calendar::read(&routine.schedule) else {
                continue;
            };
            // A new schedule counts from now, and so does one after the clock
            // was set back.
            let mut after = self
                .timers
                .get(name)
                .filter(|timer| timer.schedule == routine.schedule && timer.after <= now)
                .map_or(now, |timer| timer.after);
            let mut next = calendar.next(after);
            if next.is_some_and(|time| time <= now) {
                due.push(name.clone());
                after = now;
                next = calendar.next(now);
            }
            soonest = soonest.into_iter().chain(next).min();
            let schedule = routine.schedule.clone();
            timers.insert(name.clone(), Timer { schedule, after });
        }
        self.timers = timers;
        (due, soonest)
    }
    /// The routines whose network or battery condition has just become true.
    fn conditions(&mut self, routines: &Routines, facts: &Facts) -> Vec<String> {
        let mut due = Vec::new();
        let mut held = BTreeSet::new();
        for (name, routine) in on(routines) {
            let network = routine.on_network.to_lowercase();
            let joined = !network.is_empty()
                && facts
                    .networks
                    .iter()
                    .flatten()
                    .any(|found| found.to_lowercase() == network);
            let charge = facts.battery.flatten().map(i64::from);
            let low = charge.is_some_and(|charge| charge < routine.battery_below);
            for (is, condition) in [
                (joined, format!("network {network}: {name}")),
                (low, format!("battery {}: {name}", routine.battery_below)),
            ] {
                if is {
                    if !self.held.contains(&condition) {
                        due.push(name.clone());
                    }
                    held.insert(condition);
                }
            }
        }
        self.held = held;
        due
    }
}
/// The routines for something that is there now and was not at the last look.
fn arrivals(before: &Facts, now: &Facts, routines: &Routines) -> Vec<String> {
    let new = |before: &Option<BTreeSet<String>>, now: &Option<BTreeSet<String>>| -> Vec<String> {
        match (before, now) {
            (Some(before), Some(now)) => now
                .difference(before)
                .map(|name| name.to_lowercase())
                .collect(),
            _ => Vec::new(),
        }
    };
    let (drives, devices) = (
        new(&before.drives, &now.drives),
        new(&before.devices, &now.devices),
    );
    let displays: Vec<String> = match (&before.displays, &now.displays) {
        (Some(before), Some(now)) => now
            .iter()
            .filter(|(address, _)| !before.contains_key(*address))
            .map(|(_, name)| name.to_lowercase())
            .collect(),
        _ => Vec::new(),
    };
    let unplugged = before.battery == Some(None) && now.battery.flatten().is_some();
    let part = |found: &[String], wanted: &str| {
        !wanted.is_empty()
            && found
                .iter()
                .any(|name| name.contains(&wanted.to_lowercase()))
    };
    on(routines)
        .filter(|(_, r)| {
            part(&displays, &r.on_display)
                || r.on_display.eq_ignore_ascii_case("any") && !displays.is_empty()
                || part(&devices, &r.on_device)
                || drives.contains(&r.drive_label.to_lowercase())
                || r.on_battery_power && unplugged
        })
        .map(|(name, _)| name.clone())
        .collect()
}
/// Whether a folder that changed has become quiet. `stirred` remembers a change
/// between two looks, and `busy` tells that the routine itself is at work.
fn settled(stirred: &mut bool, changed: bool, busy: bool) -> bool {
    if busy || changed {
        *stirred = changed && !busy;
        return false;
    }
    std::mem::take(stirred)
}

/// The parts that ask Windows and start programs.
#[cfg(windows)]
mod here {
    use super::*;
    use crate::session::{Session, store};
    use happy_bot_core::{paths::is_local, schema::Config};
    use happy_bot_platform::{
        data_root,
        login::{self, Login},
        process::detach,
        surroundings::{self, Changes},
    };
    use serde_json::json;
    use std::{
        path::Path,
        process::Stdio,
        sync::Arc,
        time::{Duration, Instant},
    };
    use tokio::{
        process::{Child, Command},
        sync::Notify,
        time::sleep,
    };

    static CHANGED: Notify = Notify::const_new();
    /// Time for the network to come up after sign-in.
    const PATIENCE: Duration = Duration::from_secs(15);
    const LOOK: Duration = Duration::from_secs(5);
    /// The clock may be changed and the computer may sleep, so no wait is longer.
    const REST: Duration = Duration::from_secs(60);

    fn events(r: &Routine) -> bool {
        r.on_battery_power
            || r.battery_below > 0
            || [&r.drive_label, &r.on_network, &r.on_device, &r.on_display]
                .iter()
                .any(|text| !text.is_empty())
    }
    /// Ask only for what an enabled routine waits for.
    fn look(routines: &Routines) -> Facts {
        let any = |wanted: fn(&Routine) -> bool| on(routines).any(|(_, r)| wanted(r));
        let names = |found: Vec<String>| found.into_iter().collect::<BTreeSet<_>>();
        Facts {
            displays: any(|r| !r.on_display.is_empty()).then(surroundings::displays),
            drives: any(|r| !r.drive_label.is_empty()).then(|| names(surroundings::drives())),
            devices: any(|r| !r.on_device.is_empty()).then(|| names(surroundings::bluetooth())),
            networks: any(|r| !r.on_network.is_empty()).then(|| names(surroundings::networks())),
            battery: any(|r| r.on_battery_power || r.battery_below > 0)
                .then(surroundings::on_battery),
        }
    }

    struct Folder {
        path: String,
        changes: Changes,
        stirred: bool,
    }
    #[derive(Default)]
    struct Keeper {
        memory: Memory,
        before: Facts,
        folders: BTreeMap<String, Folder>,
        running: BTreeMap<String, Child>,
        /// When an event last started a routine. One event often comes as several.
        recent: BTreeMap<String, Instant>,
    }
    impl Keeper {
        fn events(
            &mut self,
            routines: &Routines,
            facts: Facts,
            busy: &BTreeSet<String>,
        ) -> Vec<String> {
            let mut due = self.memory.conditions(routines, &facts);
            due.extend(arrivals(&self.before, &facts, routines));
            self.before = facts;
            self.folders.retain(|name, folder| {
                routines
                    .get(name)
                    .is_some_and(|r| r.enabled && r.watch_folder == folder.path)
            });
            for (name, routine) in on(routines) {
                let path = &routine.watch_folder;
                if path.is_empty() || !is_local(Path::new(path)) {
                    continue;
                }
                let Some(folder) = self.folders.get_mut(name) else {
                    if let Ok(changes) = Changes::of(Path::new(path)) {
                        let (path, stirred) = (path.clone(), false);
                        self.folders.insert(
                            name.clone(),
                            Folder {
                                path,
                                changes,
                                stirred,
                            },
                        );
                    }
                    continue;
                };
                match folder.changes.any() {
                    Ok(changed) => {
                        if settled(&mut folder.stirred, changed, busy.contains(name)) {
                            due.push(name.clone());
                        }
                    }
                    // The folder went away. The next look tries again.
                    Err(_) => drop(self.folders.remove(name)),
                }
            }
            let now = Instant::now();
            self.recent.retain(|_, at| now.duration_since(*at) < REST);
            due.retain(|name| self.recent.insert(name.clone(), now).is_none());
            due
        }
        fn start(&mut self, name: &str, routine: &Routine) -> std::io::Result<()> {
            let program = std::env::current_exe()?.with_file_name("happy-bot.exe");
            let mut ask = Command::new(program);
            detach(ask.as_std_mut());
            let child = ask
                .args(["ask", "--background", "--notify", "--", &routine.request])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            self.running.insert(name.to_owned(), child);
            Ok(())
        }
    }

    pub(in crate::session) async fn watch(s: Arc<Session>) {
        sleep(PATIENCE).await;
        let path = data_root().join("routines.json");
        let mut keeper = Keeper {
            memory: store::json(&path, json!({}))
                .ok()
                .and_then(|value| serde_json::from_value(value).ok())
                .unwrap_or_default(),
            ..Keeper::default()
        };
        loop {
            let settings = s.settings();
            let routines = settings.value.routines.clone();
            drop(settings);
            // One that has just ended counts as running until the next look.
            let busy = keeper.running.keys().cloned().collect();
            keeper
                .running
                .retain(|_, child| matches!(child.try_wait(), Ok(None)));
            let saved = keeper.memory.clone();
            let mut due = BTreeSet::new();
            let signed_in = surroundings::signed_in();
            if signed_in.is_some() && signed_in != keeper.memory.signed_in {
                keeper.memory.signed_in = signed_in;
                keeper.memory.held.clear();
                let login = on(&routines).filter(|(_, r)| r.at_login);
                due.extend(login.map(|(name, _)| name.clone()));
            }
            let (times, next) = keeper.memory.times(&routines, Utc::now());
            due.extend(times);
            let mut wait = next
                .and_then(|time| (time - Utc::now()).to_std().ok())
                .map_or(REST, |left| left.min(REST));
            if on(&routines).any(|(_, r)| events(r) || !r.watch_folder.is_empty()) {
                wait = wait.min(LOOK);
                let asked = routines.clone();
                if let Ok(facts) = tokio::task::spawn_blocking(move || look(&asked)).await {
                    due.extend(keeper.events(&routines, facts, &busy));
                }
            } else {
                keeper.before = Facts::default();
                keeper.folders.clear();
            }
            if keeper.memory != saved && store::save(&path, &json!(keeper.memory)).is_err() {
                eprintln!("Routines: could not store when they last ran.");
            }
            for name in due {
                if !keeper.running.contains_key(&name)
                    && let Some(routine) = routines.get(&name)
                    && let Err(e) = keeper.start(&name, routine)
                {
                    eprintln!("Routines: could not start one. {e}");
                }
            }
            tokio::select! {
                _ = CHANGED.notified() => (),
                _ = sleep(wait) => (),
            }
        }
    }

    /// How many routines start by themselves, and what keeps some from it.
    fn problems(c: &Config) -> (usize, Vec<String>) {
        let mut waiting = 0;
        let mut found = Vec::new();
        for (name, r) in on(&c.routines) {
            let (timed, folder) = (!r.schedule.is_empty(), Path::new(&r.watch_folder));
            let watched = !r.watch_folder.is_empty();
            waiting += usize::from(timed || watched || r.at_login || events(r));
            if timed && Calendar::read(&r.schedule).is_none() {
                found.push(format!(
                    "{name}: the time zone in its schedule is not known."
                ));
            }
            if watched && !is_local(folder) {
                found.push(format!("{name}: choose a folder on this computer."));
            } else if watched && !folder.is_dir() {
                found.push(format!("{name}: {} was not found.", folder.display()));
            }
        }
        (waiting, found)
    }
    /// Whether every enabled routine will run, for the setup check. `None` when
    /// there is nothing to check.
    pub(in crate::session) fn check(c: &Config) -> Option<Result<String, String>> {
        let (waiting, mut found) = problems(c);
        if waiting == 0 {
            return None;
        }
        if login::state().is_ok_and(|state| state != Login::On) {
            found.push(
                "Happy Bot does not start when you sign in, so routines wait until you open it."
                    .into(),
            );
        }
        Some(if found.is_empty() {
            Ok(format!("{waiting} routines start by themselves."))
        } else {
            Err(found.join(" "))
        })
    }
    /// Take over changed settings. Problems are also logged.
    pub(in crate::session) fn sync(c: &Config) -> Vec<String> {
        CHANGED.notify_one();
        let (_, found) = problems(c);
        for problem in &found {
            eprintln!("Routines: {problem}");
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(change: impl FnOnce(&mut Routine)) -> Routines {
        let mut routine = Routine {
            request: "Do it".into(),
            ..Routine::default()
        };
        change(&mut routine);
        [("one".to_owned(), routine)].into()
    }
    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }
    fn set(names: &[&str]) -> Option<BTreeSet<String>> {
        Some(names.iter().map(|name| (*name).to_owned()).collect())
    }

    #[test]
    fn missed_times_run_once_and_never_again() {
        let mut routines = one(|r| r.schedule = "*-*-* 08:00 UTC".into());
        let mut memory = Memory::default();
        // A new routine waits for its first time.
        let (due, next) = memory.times(&routines, at("2026-12-20T09:00:00Z"));
        assert!(due.is_empty());
        assert_eq!(next, Some(at("2026-12-21T08:00:00Z")));
        // The computer was off for three days.
        let stored = serde_json::to_value(&memory).unwrap();
        let mut memory: Memory = serde_json::from_value(stored).unwrap();
        let (due, next) = memory.times(&routines, at("2026-12-23T10:00:00Z"));
        assert_eq!(due, ["one"]);
        assert_eq!(next, Some(at("2026-12-24T08:00:00Z")));
        assert!(
            memory
                .times(&routines, at("2026-12-23T10:00:01Z"))
                .0
                .is_empty()
        );
        // Neither a new schedule nor a clock set back starts anything.
        routines.get_mut("one").unwrap().schedule = "*-*-* 09:00 UTC".into();
        assert!(
            memory
                .times(&routines, at("2026-12-23T10:01:00Z"))
                .0
                .is_empty()
        );
        assert!(
            memory
                .times(&routines, at("2026-12-22T00:00:00Z"))
                .0
                .is_empty()
        );
        assert_eq!(
            memory.times(&routines, at("2026-12-22T09:00:00Z")).0,
            ["one"]
        );
        // A paused routine is forgotten.
        routines.get_mut("one").unwrap().enabled = false;
        assert_eq!(
            memory.times(&routines, at("2026-12-24T09:00:00Z")),
            (vec![], None)
        );
        assert!(memory.timers.is_empty());
    }
    #[test]
    fn a_condition_starts_a_routine_when_it_becomes_true() {
        let routines = one(|r| {
            r.on_network = "Home".into();
            r.battery_below = 20;
        });
        let mut memory = Memory::default();
        let mut look = |networks: &[&str], battery| {
            let facts = Facts {
                networks: set(networks),
                battery: Some(battery),
                ..Facts::default()
            };
            memory.conditions(&routines, &facts).len()
        };
        assert_eq!(look(&["home"], None), 1);
        assert_eq!(look(&["home", "Cafe"], Some(60)), 0);
        assert_eq!(look(&["Cafe"], Some(19)), 1);
        assert_eq!(look(&["Cafe"], Some(18)), 0);
        assert_eq!(look(&["Home"], None), 1);
        assert_eq!(look(&["Home"], Some(20)), 0);
    }
    #[test]
    fn only_what_is_new_starts_a_routine() {
        let display = |names: &[&str]| {
            let entry = |name: &&str| (format!("address of {name}"), (*name).to_owned());
            Some(names.iter().map(entry).collect())
        };
        let before = Facts {
            displays: display(&["Laptop"]),
            drives: set(&["System"]),
            devices: set(&[]),
            battery: Some(None),
            ..Facts::default()
        };
        let now = Facts {
            displays: display(&["Laptop", "DELL U2720Q"]),
            drives: set(&["System", "Backup"]),
            devices: set(&["Ada's Headphones"]),
            battery: Some(Some(90)),
            ..Facts::default()
        };
        let starts = |change: fn(&mut Routine)| {
            let routines = one(change);
            // Nothing is new on the first look, or when nobody asked before.
            assert!(arrivals(&Facts::default(), &now, &routines).is_empty());
            assert!(arrivals(&now, &now, &routines).is_empty());
            !arrivals(&before, &now, &routines).is_empty()
        };
        assert!(starts(|r| r.on_display = "any".into()));
        assert!(starts(|r| r.on_display = "dell".into()));
        assert!(!starts(|r| r.on_display = "Laptop".into()));
        assert!(starts(|r| r.drive_label = "backup".into()));
        assert!(!starts(|r| r.drive_label = "back".into()));
        assert!(starts(|r| r.on_device = "headphones".into()));
        assert!(starts(|r| r.on_battery_power = true));
        assert!(!starts(|_| ()));
        assert!(!starts(|r| {
            r.on_battery_power = true;
            r.enabled = false;
        }));
    }
    #[test]
    fn a_folder_counts_once_it_is_quiet_and_not_through_the_routine_itself() {
        let mut stirred = false;
        let looks = [
            (false, false, false),
            (true, false, false),
            (true, false, false),
            (false, false, true),
            (true, true, false),
            (false, true, false),
            (false, false, false),
        ];
        for (changed, busy, due) in looks {
            assert_eq!(settled(&mut stirred, changed, busy), due);
        }
    }
}
