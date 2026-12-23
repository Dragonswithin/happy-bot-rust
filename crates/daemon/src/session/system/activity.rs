//! When the mascot reacts to the computer: `Cues` turns sensor samples into
//! states with thresholds and delays, and `watch` samples the conditions behind
//! the nudges once a minute. `session::icon` publishes both to the clients.
use super::super::{Session, icon::enabled, platform, process};
use super::readings;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Cue {
    since: Option<f64>,
    active: bool,
}
impl Cue {
    fn sample(
        &mut self,
        value: Option<f64>,
        high: f64,
        low: f64,
        on: f64,
        off: f64,
        now: f64,
    ) -> bool {
        if let Some(n) = value.filter(|v| v.is_finite()) {
            if if self.active { n <= low } else { n >= high } {
                if now - *self.since.get_or_insert(now) >= if self.active { off } else { on } {
                    self.active = !self.active;
                    self.since = None;
                }
            } else {
                self.since = None
            }
        } else {
            *self = Self::default()
        }
        self.active
    }
}
#[derive(Default)]
pub(super) struct Cues {
    busy: Cue,
    hot: Cue,
    memory: Cue,
    up: Cue,
    down: Cue,
    last: f64,
}
impl Cues {
    pub fn update(&mut self, v: &Value, now: f64) -> Value {
        if now - self.last > 5. {
            *self = Self::default()
        }
        self.last = now;
        let high = v["high"].as_f64();
        let cpu = high.and(v["temp"].as_f64());
        let high = high.unwrap_or_default();
        let mem = v["pressure"]
            .as_bool()
            .and_then(|p| if p { v["memory"].as_f64() } else { Some(0.) });
        let rate = 256. * 1024.;
        json!({"busy":self.busy.sample(v["cpu"].as_f64(),85.,65.,10.,8.,now),
            "hot":self.hot.sample(cpu,high,high-5.,10.,20.,now),
            "low_memory":self.memory.sample(mem,90.,85.,15.,20.,now),
            "downloading":self.down.sample(v["receive"].as_f64(),rate,rate/4.,3.,5.,now),
            "uploading":self.up.sample(v["send"].as_f64(),rate,rate/4.,3.,5.,now)})
    }
}
async fn updates() -> Option<bool> {
    for (kind, args) in [
        ("pacman", &["-Quq"][..]),
        ("apt", &["list", "--upgradable"][..]),
        ("dnf", &["--cacheonly", "--noplugins", "check-update"][..]),
    ] {
        let Ok(mut cmd) = process::command(kind) else {
            continue;
        };
        let output = process::run(cmd.env("LC_ALL", "C").args(args), &[], 2 * 1024 * 1024, 5)
            .await
            .ok()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        return match kind {
            "dnf" if output.code == Some(100) => Some(true),
            "pacman" if output.code == Some(1) && output.stderr.is_empty() => Some(false),
            _ if !output.success => None,
            "apt" => Some(stdout.lines().any(|line| {
                line.split_once('/')
                    .is_some_and(|(name, _)| !name.is_empty() && !name.contains(' '))
            })),
            _ => Some(!stdout.trim().is_empty()),
        };
    }
    None
}
fn disk() -> Option<bool> {
    let mut ok = true;
    for path in [platform::home().as_path(), Path::new("/")] {
        if let Ok(space) = happy_bot_platform::disk::space(path)
            && space.total > 0
        {
            if space.free <= 10 * 1024 * 1024 * 1024 && space.free <= space.total / 10 {
                return Some(true);
            }
        } else {
            ok = false
        }
    }
    ok.then_some(false)
}
pub(super) async fn watch(s: Arc<Session>) {
    let mut last = None::<(Instant, Option<bool>)>;
    loop {
        let flags = enabled(&s.settings().value.ui);
        let mut conditions = [None; 4];
        if flags[0] {
            let v = readings::battery();
            conditions[0] = v["percent"]
                .as_u64()
                .map(|n| n <= 20 && v["status"] == "Discharging")
        }
        if flags[1] {
            conditions[1] = disk()
        }
        if flags[2] {
            conditions[2] = Some(Path::new("/run/reboot-required").is_file())
        }
        if flags[3] {
            if last.is_none_or(|v| v.0.elapsed() >= Duration::from_secs(900)) {
                last = Some((Instant::now(), updates().await))
            }
            conditions[3] = last.and_then(|v| v.1)
        } else {
            last = None
        }
        let new = s.monitor.icon.nudges(&s.settings().value.ui, conditions);
        for kind in new {
            s.phones.tell(crate::session::phone::nudge(kind));
        }
        tokio::select! {
            _=s.monitor.nudges.notified()=>{},
            _=tokio::time::sleep(Duration::from_secs(60))=>{}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mascot_never_infers_a_cooling_threshold() {
        let mut c = Cues::default();
        for t in 0..60 {
            let v = c.update(
                &json!({"temp":100,"cpu":91,"memory":99,"pressure":false}),
                t as f64,
            );
            assert_eq!(v["hot"], false);
            assert_eq!(v["busy"], t >= 10);
            assert_eq!(v["low_memory"], false);
        }
        for t in 60..75 {
            let v = c.update(&json!({"temp":86,"high":85,"cpu":10}), t as f64);
            assert_eq!(v["hot"], t >= 70);
            assert_eq!(v["busy"], t < 68);
        }
    }
}
