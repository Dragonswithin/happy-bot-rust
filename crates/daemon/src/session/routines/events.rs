//! Session triggers without timer units. Only listen for requested events.
//! BlueZ and UPower publish transitions. For DRM, take a baseline and compare
//! connected outputs while display routines are enabled.
use super::{Routine, Session, units};
use crate::session::platform;
use futures_util::StreamExt;
use happy_bot_platform::process::detach;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{process::Command, sync::Notify, task::JoinHandle, time::sleep};
use zbus::{Connection, MatchRule, MessageStream, zvariant::OwnedValue};

pub(super) static CHANGED: Notify = Notify::const_new();
const POWER: &str = "org.freedesktop.UPower";
const POWER_PATH: &str = "/org/freedesktop/UPower";
const BLUEZ: &str = "org.bluez";
const DEVICE: &str = "org.bluez.Device1";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Device,
    Battery,
    Display,
    Login,
}

impl Kind {
    fn enabled(self, routine: &Routine) -> bool {
        routine.enabled
            && match self {
                Self::Device => !routine.on_device.is_empty(),
                Self::Display => !routine.on_display.is_empty(),
                Self::Battery => routine.on_battery_power,
                Self::Login => routine.at_login,
            }
    }
    fn matches(self, r: &Routine, detail: &str) -> bool {
        self.enabled(r)
            && match self {
                Self::Device => detail.contains(&r.on_device.to_lowercase()),
                Self::Display => {
                    r.on_display.eq_ignore_ascii_case("any")
                        || detail.contains(&r.on_display.to_lowercase())
                }
                Self::Battery | Self::Login => true,
            }
    }
}

#[derive(Default)]
struct Recent(BTreeMap<String, Instant>);
impl Recent {
    fn first(&mut self, name: &str, now: Instant) -> bool {
        self.0
            .retain(|_, at| now.duration_since(*at) < Duration::from_secs(60));
        if self.0.contains_key(name) {
            return false;
        }
        self.0.insert(name.to_owned(), now);
        true
    }
    fn fire(&mut self, s: &Session, kind: Kind, detail: &str) {
        let detail = detail.to_lowercase();
        for (name, routine) in &s.settings().value.routines {
            if !kind.matches(routine, &detail) || !self.first(name, Instant::now()) {
                continue;
            }
            // Use the same background request path and approval policy as
            // the scheduled units. Pass the request as one literal argument.
            let mut ask = Command::new(units::launcher());
            detach(ask.as_std_mut());
            let child = ask
                .args(["ask", "--background", "--notify", "--", &routine.request])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            match child {
                Ok(mut child) => {
                    tokio::spawn(async move {
                        let _ = child.wait().await;
                    });
                }
                Err(e) => eprintln!("Could not launch a routine. {e}"),
            }
        }
    }
}

fn claim_login(dir: &Path) -> bool {
    // XDG_RUNTIME_DIR survives a service restart and goes away at logout.
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(dir.join("login-routines-ran"))
        .is_ok()
}

fn display_name(edid: &[u8]) -> String {
    for offset in (54..126).step_by(18) {
        if let Some(block) = edid.get(offset..offset + 18)
            && block.starts_with(&[0, 0, 0, 0xfc])
        {
            let name = block[5..]
                .split(|b| *b == b'\n' || *b == 0)
                .next()
                .unwrap_or_default();
            return String::from_utf8_lossy(name).trim().to_owned();
        }
    }
    String::new()
}

type Outputs = BTreeMap<String, String>;
fn connected(root: &Path) -> std::io::Result<Outputs> {
    let mut result = Outputs::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        let Some(name) = path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| s.starts_with("card"))
            .and_then(|s| s.split_once('-').map(|(_, n)| n))
        else {
            continue;
        };
        let status = fs::read_to_string(path.join("status"))?;
        if status.trim() == "connected" {
            let edid = fs::read(path.join("edid")).unwrap_or_default();
            result.insert(
                path.to_string_lossy().into_owned(),
                format!("{name} {}", display_name(&edid)),
            );
        }
    }
    Ok(result)
}
fn additions(previous: &mut Option<Outputs>, current: Outputs) -> Vec<String> {
    let new = previous
        .as_ref()
        .map(|old| {
            current
                .iter()
                .filter(|(path, _)| !old.contains_key(*path))
                .map(|(_, name)| name.clone())
                .collect()
        })
        .unwrap_or_default();
    *previous = Some(current);
    new
}
async fn displays(s: Arc<Session>) {
    let mut previous = None;
    let mut recent = Recent::default();
    loop {
        let state = tokio::task::spawn_blocking(|| connected(Path::new("/sys/class/drm"))).await;
        if let Ok(Ok(outputs)) = state {
            for detail in additions(&mut previous, outputs) {
                recent.fire(&s, Kind::Display, &detail);
            }
        }
        sleep(Duration::from_secs(3)).await;
    }
}

async fn alias(bus: &Connection, path: &str) -> zbus::Result<String> {
    let value: OwnedValue = bus
        .call_method(
            Some(BLUEZ),
            path,
            Some(PROPERTIES),
            "Get",
            &(DEVICE, "Alias"),
        )
        .await?
        .body()
        .deserialize()?;
    Ok(String::try_from(value)?)
}
async fn signals(s: &Session, kind: Kind, recent: &mut Recent) -> zbus::Result<()> {
    let bus = zbus::connection::Builder::system()?
        .method_timeout(Duration::from_secs(3))
        .build()
        .await?;
    let (service, interface, key) = if kind == Kind::Device {
        (BLUEZ, DEVICE, "Connected")
    } else {
        (POWER, POWER, "OnBattery")
    };
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(service)?
        .interface(PROPERTIES)?
        .member("PropertiesChanged")?
        .arg(0, interface)?;
    let rule = if kind == Kind::Battery {
        rule.path(POWER_PATH)?
    } else {
        rule
    };
    let mut messages = MessageStream::for_match_rule(rule.build(), &bus, None).await?;
    type Change = (String, HashMap<String, OwnedValue>, Vec<String>);
    while let Some(msg) = messages.next().await {
        let msg = msg?;
        let Ok((changed, properties, _)) = msg.body().deserialize::<Change>() else {
            continue;
        };
        if changed != interface
            || properties.get(key).and_then(|v| bool::try_from(v).ok()) != Some(true)
        {
            continue;
        }
        if kind == Kind::Battery {
            recent.fire(s, kind, "");
        } else if let Some(path) = msg.header().path()
            && let Ok(name) = alias(&bus, path.as_str()).await
        {
            recent.fire(s, kind, &name);
        }
    }
    Ok(())
}

async fn listen(s: Arc<Session>, kind: Kind) {
    if kind == Kind::Display {
        return displays(s).await;
    }
    let mut recent = Recent::default();
    loop {
        let _ = signals(&s, kind, &mut recent).await;
        sleep(Duration::from_secs(15)).await;
    }
}

pub(in crate::session) async fn watch(s: Arc<Session>) {
    if claim_login(&platform::runtime_root())
        && s.settings()
            .value
            .routines
            .values()
            .any(|r| Kind::Login.enabled(r))
    {
        let session = s.clone();
        tokio::spawn(async move {
            sleep(Duration::from_secs(15)).await;
            Recent::default().fire(&session, Kind::Login, "");
        });
    }
    let mut jobs: BTreeMap<Kind, JoinHandle<()>> = BTreeMap::new();
    loop {
        let snapshot = s.settings();
        for kind in [Kind::Display, Kind::Device, Kind::Battery] {
            if snapshot.value.routines.values().any(|r| kind.enabled(r)) {
                jobs.entry(kind)
                    .or_insert_with(|| tokio::spawn(listen(s.clone(), kind)));
            } else if let Some(job) = jobs.remove(&kind) {
                job.abort();
            }
        }
        drop(snapshot);
        CHANGED.notified().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_displays_are_the_baseline_and_attachments_match_by_name_or_connector() {
        let root = tempfile::tempdir().unwrap();
        let display = root.path().join("card0-HDMI-A-1");
        fs::create_dir(&display).unwrap();
        let mut edid = [0; 128];
        edid[57] = 0xfc;
        edid[59..64].copy_from_slice(b"Desk\n");
        fs::write(display.join("edid"), edid).unwrap();
        fs::write(display.join("status"), "connected\n").unwrap();
        let mut old = None;
        let mut update = || additions(&mut old, connected(root.path()).unwrap());
        assert!(update().is_empty());
        fs::write(display.join("status"), "disconnected\n").unwrap();
        assert!(update().is_empty());
        fs::write(display.join("status"), "connected\n").unwrap();
        let items = update();
        assert_eq!(items, ["HDMI-A-1 Desk"]);
        assert!(update().is_empty());
        for name in ["any", "Desk", "HDMI"] {
            let routine = Routine {
                on_display: name.into(),
                ..Default::default()
            };
            assert!(Kind::Display.matches(&routine, &items[0].to_lowercase()));
        }
    }
    #[test]
    fn login_only_once_and_duplicate_device_events_are_coalesced() {
        let root = tempfile::tempdir().unwrap();
        assert!(claim_login(root.path()));
        assert!(!claim_login(root.path()));
        let mut seen = Recent::default();
        let now = Instant::now();
        assert!(seen.first("headphones", now));
        assert!(!seen.first("headphones", now + Duration::from_secs(59)));
        assert!(seen.first("headphones", now + Duration::from_secs(60)));
        let mut r = Routine {
            on_device: "Phone".into(),
            at_login: true,
            on_battery_power: true,
            ..Default::default()
        };
        for k in [Kind::Device, Kind::Battery, Kind::Login] {
            r.enabled = true;
            assert!(k.matches(&r, "headphones"));
            r.enabled = false;
            assert!(!k.matches(&r, "headphones"));
        }
    }
}
