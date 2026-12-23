//! Snapshot programs without returning command lines. The Stop button sends a
//! single TERM through a pidfd after revalidating owner, start time and role.
use super::super::{
    api::{Fault, Input, Result},
    permissions, platform,
};
use super::{paths, text};
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use serde::Serialize;
use serde_json::json;
use std::{collections::HashMap, path::Path, time::Instant};

fn essential(name: &str) -> bool {
    matches!(
        name,
        "plasmashell"
            | "kwin_wayland"
            | "ksmserver"
            | "systemd"
            | "startplasma-wayland"
            | "plasma_session"
            | "kded6"
            | "dbus-daemon"
            | "dbus-broker"
            | "pipewire"
            | "pipewire-pulse"
            | "wireplumber"
            | "gnome-shell"
            | "gnome-session-binary"
            | "sway"
            | "swaylock"
            | "Hyprland"
            | "hyprlock"
            | "cosmic-comp"
            | "cosmic-session"
            | "weston"
            | "kscreenlocker_greet"
            | "happy-bot-ui"
            | "happy-bot-daemon"
    ) || name.starts_with("xdg-desktop-portal")
}
#[derive(Serialize)]
struct Row {
    pid: i32,
    name: String,
    user: String,
    started: u64,
    cpu_percent: f64,
    memory: u64,
    mine: bool,
    protected: bool,
    #[serde(skip)]
    ticks: u64,
}
fn read(path: &Path, users: &mut HashMap<u32, String>) -> Option<Row> {
    let pid = path.file_name()?.to_str()?.parse::<i32>().ok()?;
    let stat = text(path.join("stat"));
    let (base, body) = stat.rsplit_once(") ")?;
    let comm = base.split_once('(')?.1;
    let fields = body.split_whitespace().collect::<Vec<_>>();
    if fields.first() == Some(&"Z") {
        return None;
    }
    let n = |i: usize| fields.get(i)?.parse::<u64>().ok();
    let ticks = n(11)?.saturating_add(n(12)?);
    let started = n(19)?;
    let uid = text(path.join("status")).lines().find_map(|v| {
        v.strip_prefix("Uid:")?
            .split_whitespace()
            .next()?
            .parse::<u32>()
            .ok()
    })?;
    let mine = platform::uid() == uid;
    let user = users
        .entry(uid)
        .or_insert_with(|| {
            nix::unistd::User::from_uid(nix::unistd::Uid::from_raw(uid))
                .ok()
                .flatten()
                .map_or_else(|| uid.to_string(), |u| u.name)
        })
        .clone();
    let name = std::fs::read_link(path.join("exe"))
        .ok()
        .map(|p| super::name(&p))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| comm.into());
    let protected =
        pid <= 1 || pid as u32 == std::process::id() || essential(&name) || essential(comm);
    let memory = n(21)
        .unwrap_or_default()
        .saturating_mul(rustix::param::page_size() as u64);
    Some(Row {
        pid,
        name,
        user,
        started,
        cpu_percent: 0.,
        memory,
        mine,
        protected,
        ticks,
    })
}
#[derive(Default)]
pub(super) struct Programs {
    time: Option<Instant>,
    rows: Vec<Row>,
}
impl Programs {
    pub fn top(&mut self, r: &Input) -> Result {
        let sort = match r.arg("sort") {
            key @ ("memory" | "user") => key,
            _ => "cpu",
        };
        let desc = match r.arg("order") {
            "asc" => false,
            "desc" => true,
            _ => sort != "user",
        };
        let now = Instant::now();
        let elapsed = self
            .time
            .map(|then| now.duration_since(then).as_secs_f64())
            .unwrap_or_default();
        if elapsed >= 0.5 || self.rows.is_empty() {
            let previous = self
                .rows
                .iter()
                .map(|row| ((row.pid, row.started), row.ticks))
                .collect::<HashMap<_, _>>();
            let mut users = HashMap::new();
            let total =
                rustix::param::clock_ticks_per_second() as f64 * super::cores() as f64 * elapsed;
            self.rows = paths("/proc", "")
                .iter()
                .filter_map(|path| read(path, &mut users))
                .map(|mut row| {
                    if total > 0.
                        && elapsed < 30.
                        && let Some(old) = previous.get(&(row.pid, row.started))
                    {
                        row.cpu_percent =
                            (1000. * row.ticks.saturating_sub(*old) as f64 / total).round() / 10.;
                    }
                    row
                })
                .collect();
            self.time = Some(now)
        }
        self.rows.sort_by(|a, b| {
            let cpu = a.cpu_percent.total_cmp(&b.cpu_percent);
            let mem = a.memory.cmp(&b.memory);
            let order = match sort {
                "user" => (a.user.to_lowercase(), a.name.to_lowercase(), a.pid).cmp(&(
                    b.user.to_lowercase(),
                    b.name.to_lowercase(),
                    b.pid,
                )),
                "memory" => mem.then(cpu).then(b.pid.cmp(&a.pid)),
                _ => cpu.then(mem).then(b.pid.cmp(&a.pid)),
            };
            if desc { order.reverse() } else { order }
        });
        Ok(json!({"ok":true,"sort":sort,"programs":&self.rows[..self.rows.len().min(25)]}))
    }
}
pub(super) fn stop(r: &Input, client: &crate::session::turns::Client) -> Result {
    let pid = r.body["pid"]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .filter(|n| *n > 1)
        .and_then(Pid::from_raw)
        .ok_or_else(|| Fault::invalid("Choose a program to stop."))?;
    let gone = || {
        Fault::new(
            "conflict",
            "That program is no longer running or cannot be identified.",
        )
    };
    let fd = pidfd_open(pid, PidfdFlags::empty()).map_err(|_| gone())?;
    let program = read(
        &Path::new("/proc").join(pid.as_raw_pid().to_string()),
        &mut HashMap::new(),
    )
    .ok_or_else(gone)?;
    if r.body.get("started").is_some_and(|t| *t != program.started) {
        return Err(gone());
    }
    if !program.mine {
        return Err(Fault::denied("That program belongs to another user."));
    }
    if program.protected {
        return Err(Fault::denied(
            "That program keeps the desktop or Happy Bot running.",
        ));
    }
    permissions::audit_for(
        &json!({"name":"stop_program","arguments":{"name":program.name,"pid":program.pid}}),
        "change",
        "chosen in System info",
        client,
        None,
    )?;
    pidfd_send_signal(fd, Signal::TERM).map_err(|_| gone())?;
    Ok(json!({"ok":true,"message":format!("Asked {} to quit.",program.name)}))
}
