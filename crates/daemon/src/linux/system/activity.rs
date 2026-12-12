//! Cues are shared between the app and Plasma. Clients long-poll changes,
//! so an idle desktop does not start a new Qt client on every sample.
use super::super::{
    Session,
    api::{self, Fault, Input, Result},
    platform, process, store, web,
};
use super::readings;
use happy_bot_core::schema::Ui;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::watch;

const KINDS: [&str; 4] = ["battery", "disk", "restart", "updates"];
fn enabled(ui: &Ui) -> [bool; 4] {
    [
        ui.nudge_battery,
        ui.nudge_disk,
        ui.nudge_restart,
        ui.nudge_updates,
    ]
    .map(|v| v && ui.mascot_nudges)
}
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
fn revision(when: f64) -> String {
    if when == 0. {
        String::new()
    } else {
        when.to_string()
    }
}
fn marker() -> std::path::PathBuf {
    platform::runtime_root().join("conversations-cleared-at")
}
pub(in super::super) struct Activity {
    state: watch::Sender<Value>,
    dismissed: Mutex<[bool; 4]>,
}
impl Default for Activity {
    fn default() -> Self {
        let state = json!({"ok":true,"revision":format!("{:.0}",store::now()*1e6),
            "hot":false,"busy":false,"low_memory":false,"downloading":false,"uploading":false,
            "recording":false,"nudges":[],"search_clear_revision":"","conversation_clear_revision":""});
        Self {
            state: watch::channel(state).0,
            dismissed: Mutex::default(),
        }
    }
}
impl Activity {
    pub fn start(&self) {
        let chats = store::json(&marker(), Value::Null)
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or_default();
        self.publish(json!({"search_clear_revision":revision(web::revision()),"conversation_clear_revision":revision(chats)}))
    }
    pub fn conversation_clear(&self) -> Result<()> {
        let now = store::now();
        self.publish(json!({"conversation_clear_revision":revision(now)}));
        store::save(&marker(), &json!(now))
    }
    pub fn publish(&self, changes: Value) {
        self.state.send_if_modified(move |state| {
            let Some(map) = changes.as_object() else {
                return false;
            };
            if map.iter().all(|(k, v)| state[k] == *v) {
                return false;
            }
            for (k, v) in map {
                state[k] = v.clone()
            }
            state["revision"] = state["revision"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or_default()
                .wrapping_add(1)
                .to_string()
                .into();
            true
        });
    }
    async fn wait(&self, seen: &str) -> Result {
        let mut rx = self.state.subscribe();
        if rx.borrow_and_update()["revision"] == seen {
            let _ = tokio::time::timeout(Duration::from_secs(24), rx.changed()).await;
        }
        let result = rx.borrow_and_update().clone();
        Ok(result)
    }
    fn hide(&self, kind: &str) -> Result {
        let pos = KINDS
            .iter()
            .position(|k| *k == kind)
            .ok_or_else(|| Fault::invalid("Choose a known desktop cue."))?;
        let mut hidden = self.dismissed.lock().map_err(|_| store::storage())?;
        let mut current = self.state.borrow()["nudges"].clone();
        if let Some(list) = current.as_array_mut()
            && list.iter().any(|item| item == kind)
        {
            hidden[pos] = true;
            list.retain(|item| item != kind);
            self.publish(json!({"nudges":list}))
        }
        Ok(api::ok())
    }
    fn nudges(&self, ui: &Ui, conditions: [Option<bool>; 4]) {
        let available = enabled(ui);
        let Ok(mut hidden) = self.dismissed.lock() else {
            return;
        };
        let mut items = Vec::new();
        for (i, kind) in KINDS.iter().enumerate() {
            if conditions[i] == Some(false) {
                hidden[i] = false
            }
            if conditions[i] == Some(true) && available[i] && !hidden[i] {
                items.push(kind)
            }
        }
        self.publish(json!({"nudges":items}))
    }
}
pub(in super::super) async fn route(s: &Session, r: &Input) -> Result {
    if r.path == "/icon/activity" {
        s.monitor.icon.wait(r.arg("seen")).await
    } else {
        s.monitor.icon.hide(r.arg("kind"))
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
        if let Ok(st) = nix::sys::statvfs::statvfs(path)
            && st.blocks() > 0
        {
            let free = st.blocks_available();
            if free.saturating_mul(st.fragment_size()) <= 10 * 1024 * 1024 * 1024
                && free <= st.blocks() / 10
            {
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
        s.monitor.icon.nudges(&s.settings().value.ui, conditions);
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
    #[tokio::test]
    async fn dismissal_survives_unknown_until_condition_clears() {
        let icon = Activity::default();
        let ui = Ui::default();
        let check = |value| icon.nudges(&ui, [value, None, None, None]);
        check(Some(true));
        assert_eq!(icon.wait("").await.unwrap()["nudges"], json!(["battery"]));
        icon.hide("battery").unwrap();
        check(None);
        check(Some(true));
        assert_eq!(icon.wait("").await.unwrap()["nudges"], json!([]));
        check(Some(false));
        check(Some(true));
        assert_eq!(icon.wait("").await.unwrap()["nudges"], json!(["battery"]))
    }
}
