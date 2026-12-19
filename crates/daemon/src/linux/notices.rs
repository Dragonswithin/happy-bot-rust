//! The record of the desktop's notifications that answers "what did I miss?",
//! and the watcher that fills it and presses notification buttons.
//!
//! Plasma shares notifications with registered watchers only: `start`
//! exports `org.kde.NotificationWatcher` at `/NotificationWatcher` on the
//! shared session connection, calls `org.kde.NotificationManager.RegisterWatcher`
//! whenever `org.freedesktop.Notifications` (re)appears, accepts calls only
//! from that server's current unique name, and follows the screen locker's
//! `ActiveChanged` so the record knows when the user was away. `ready` turns
//! true once the watcher is exported on a session bus, before any server
//! accepts it, as the reference offers the notification tools
//! (`notification_watcher.start`); without a session bus they are not
//! offered.
//!
//! What is kept matches Plasma's own history: applications and services the
//! user hid in `plasmanotifyrc` (`ShowInHistory=false`), transient and
//! low-priority notifications (unless `LowPriorityHistory`) are skipped; text
//! is plain. Storage is one 0600 JSON file in the runtime directory
//! (`notifications.json`, removed at logout, reused across restarts), at most
//! `MAX_ENTRIES` and none older than `MAX_AGE`. Entry ids are Happy Bot's
//! own (`n1`, `n2`…); the server's number and bus name allow pressing buttons
//! while that notification is still shown. One mutex guards the record and
//! every change is written at once.
use super::{
    api::{Fault, Result},
    bus, platform, store,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use zbus::{message::Header, zvariant::OwnedValue};

pub(super) const MAX_AGE: f64 = 48.0 * 3600.0;
const MAX_ENTRIES: usize = 400;
const MAX_BODY: usize = 1500;
const SERVER: &str = "org.freedesktop.Notifications";
const SERVER_PATH: &str = "/org/freedesktop/Notifications";
const MANAGER: &str = "org.kde.NotificationManager";
const SCREENSAVER: &str = "org.freedesktop.ScreenSaver";

static READY: AtomicBool = AtomicBool::new(false);
static OWNER: Mutex<Option<String>> = Mutex::new(None);
static LOCK: Mutex<()> = Mutex::new(());

pub(super) fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}
pub(super) fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}
fn path() -> std::path::PathBuf {
    platform::runtime_root().join("notifications.json")
}
fn load() -> Value {
    store::bytes(&path(), 8 * 1024 * 1024)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(Value::is_object)
        .unwrap_or_else(
            || json!({"next": 1, "entries": [], "locked_at": null, "unlocked_at": null}),
        )
}
fn save(mut doc: Value) -> Result<()> {
    let cutoff = now() - MAX_AGE;
    let mut entries: Vec<Value> = doc["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["time"].as_f64().is_some_and(|t| t >= cutoff))
        .cloned()
        .collect();
    let skip = entries.len().saturating_sub(MAX_ENTRIES);
    entries.drain(..skip);
    doc["entries"] = Value::Array(entries);
    store::replace(
        &path(),
        &serde_json::to_vec(&doc).map_err(|_| store::storage())?,
    )
}
/// A notification body without markup: line breaks kept, tags removed, entities decoded.
pub(super) fn plain_text(text: &str) -> String {
    let breaks = regex::Regex::new(r"(?i)<br\s*/?>").unwrap();
    let tags = regex::Regex::new(r"<[^>]+>").unwrap();
    let text = breaks.replace_all(text, "\n");
    let text = tags.replace_all(&text, "");
    let mut out = text.into_owned();
    for (from, to) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&apos;", "'"),
        ("&nbsp;", "\u{a0}"),
        ("&amp;", "&"),
    ] {
        out = out.replace(from, to);
    }
    out.trim().to_owned()
}
/// `(hidden (group, name) pairs, low-priority history)` from Plasma's settings.
fn rules() -> (Vec<(String, String)>, bool) {
    let text =
        std::fs::read_to_string(platform::config_root().join("plasmanotifyrc")).unwrap_or_default();
    let (mut hidden, mut low, mut group) = (vec![], false, Vec::<String>::new());
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            group = line
                .split('[')
                .filter_map(|p| p.split_once(']').map(|(g, _)| g.to_owned()))
                .collect();
            continue;
        }
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        let value = value.trim().to_lowercase();
        if key.trim() == "ShowInHistory" && value == "false" && group.len() == 2 {
            hidden.push((group[0].clone(), group[1].clone()));
        } else if key.trim() == "LowPriorityHistory" && group == ["Notifications"] {
            low = value == "true";
        }
    }
    (hidden, low)
}
fn hint_text(hints: &HashMap<String, OwnedValue>, name: &str) -> String {
    hints
        .get(name)
        .and_then(|v| String::try_from(v.clone()).ok())
        .unwrap_or_default()
}
fn kept(app: &str, hints: &HashMap<String, OwnedValue>) -> bool {
    if hints
        .get("transient")
        .and_then(|v| bool::try_from(v.clone()).ok())
        == Some(true)
    {
        return false;
    }
    let (hidden, low) = rules();
    let urgency = hints.get("urgency").and_then(|v| {
        u8::try_from(v.clone())
            .ok()
            .map(i64::from)
            .or_else(|| i32::try_from(v.clone()).ok().map(i64::from))
    });
    if urgency == Some(0) && !low {
        return false;
    }
    let service = hint_text(hints, "x-kde-appname");
    if !service.is_empty() {
        return !hidden.contains(&("Services".into(), service));
    }
    let entry = hint_text(hints, "desktop-entry");
    let entry = if entry.is_empty() {
        app.to_owned()
    } else {
        entry
    };
    !hidden.contains(&("Applications".into(), entry))
}
fn received(
    owner: &str,
    id: u32,
    app: &str,
    summary: &str,
    body: &str,
    actions: &[String],
    hints: &HashMap<String, OwnedValue>,
) -> Result<()> {
    if !kept(app, hints) {
        return Ok(());
    }
    let display = Some(hint_text(hints, "x-kde-display-appname"))
        .filter(|s| !s.is_empty())
        .or_else(|| Some(app.to_owned()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "An application".into());
    let fields = json!({
        "app": display, "desktop_entry": hint_text(hints, "desktop-entry"),
        "summary": plain_text(summary), "body": plain_text(body).chars().take(MAX_BODY).collect::<String>(),
        "actions": actions.as_chunks::<2>().0.iter().map(|p| json!([p[0], p[1]])).collect::<Vec<_>>(),
        "time": now(), "closed": false,
    });
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    let mut doc = load();
    let entries = doc["entries"].as_array_mut().ok_or_else(store::storage)?;
    if let Some(entry) = entries
        .iter_mut()
        .find(|e| e["owner"] == owner && e["server_id"] == id)
    {
        for (k, v) in fields.as_object().unwrap() {
            entry[k] = v.clone();
        }
    } else {
        let next = doc["next"].as_u64().unwrap_or(1);
        let mut entry = json!({"id": format!("n{next}"), "owner": owner, "server_id": id});
        for (k, v) in fields.as_object().unwrap() {
            entry[k] = v.clone();
        }
        doc["entries"].as_array_mut().unwrap().push(entry);
        doc["next"] = json!(next + 1);
    }
    save(doc)
}
fn closed(owner: &str, id: u32) -> Result<()> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    let mut doc = load();
    if let Some(e) = doc["entries"].as_array_mut().and_then(|v| {
        v.iter_mut()
            .find(|e| e["owner"] == owner && e["server_id"] == id && e["closed"] == false)
    }) {
        e["closed"] = json!(true);
        return save(doc);
    }
    Ok(())
}
fn screen_locked(active: bool, since: Option<f64>) -> Result<()> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    let mut doc = load();
    if active {
        doc["locked_at"] = json!(since.unwrap_or_else(now));
        doc["unlocked_at"] = Value::Null;
    } else if !doc["locked_at"].is_null() {
        doc["unlocked_at"] = json!(now());
    }
    save(doc)
}
/// `(locked, unlocked or None while still locked)` for the screen's last lock.
pub(super) fn away_period() -> Option<(f64, Option<f64>)> {
    let doc = load();
    Some((doc["locked_at"].as_f64()?, doc["unlocked_at"].as_f64()))
}
/// Kept notifications that arrived at or after `since`, oldest first.
pub(super) fn entries(since: f64) -> Vec<Value> {
    load()["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["time"].as_f64().is_some_and(|t| t >= since))
        .cloned()
        .collect()
}
pub(super) fn find(id: &str) -> Option<Value> {
    load()["entries"]
        .as_array()?
        .iter()
        .find(|e| e["id"] == id)
        .cloned()
}
/// Press one of an entry's buttons, which only its own, still-showing notification can take.
pub(super) async fn press(entry: &Value, key: &str) -> Result<()> {
    if entry["closed"] == true {
        return Err(Fault::failed(
            "that notification is no longer there to press",
        ));
    }
    let owner = OWNER.lock().ok().and_then(|o| o.clone());
    if owner.is_none() || entry["owner"].as_str() != owner.as_deref() {
        return Err(Fault::failed(
            "the desktop restarted since that notification arrived, so its buttons are gone",
        ));
    }
    let manager = bus::proxy(SERVER, SERVER_PATH, MANAGER).await?;
    manager
        .call_method(
            "InvokeAction",
            &(entry["server_id"].as_u64().unwrap_or(0) as u32, key),
        )
        .await
        .map_err(|e| Fault::failed(e.to_string()))?;
    Ok(())
}

struct Watcher;
fn from_server(header: &Header<'_>) -> bool {
    let owner = OWNER.lock().ok().and_then(|o| o.clone());
    header.sender().map(|s| s.to_string()) == owner && owner.is_some()
}
#[zbus::interface(name = "org.kde.NotificationWatcher")]
impl Watcher {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        id: u32,
        app_name: String,
        _replaces_id: u32,
        _app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        _timeout: i32,
        #[zbus(header)] header: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        if !from_server(&header) {
            return Err(zbus::fdo::Error::AccessDenied(
                "only the notification server".into(),
            ));
        }
        let owner = header.sender().map(|s| s.to_string()).unwrap_or_default();
        if received(&owner, id, &app_name, &summary, &body, &actions, &hints).is_err() {
            eprintln!("Could not keep a notification.");
        }
        Ok(())
    }
    fn close_notification(
        &self,
        id: u32,
        #[zbus(header)] header: Header<'_>,
    ) -> zbus::fdo::Result<()> {
        if !from_server(&header) {
            return Err(zbus::fdo::Error::AccessDenied(
                "only the notification server".into(),
            ));
        }
        let _ = closed(
            &header.sender().map(|s| s.to_string()).unwrap_or_default(),
            id,
        );
        Ok(())
    }
}
async fn register(conn: &zbus::Connection) -> bool {
    let Ok(dbus) = zbus::fdo::DBusProxy::new(conn).await else {
        return false;
    };
    let Ok(owner) = dbus.get_name_owner(SERVER.try_into().unwrap()).await else {
        return false;
    };
    if let Ok(mut o) = OWNER.lock() {
        *o = Some(owner.to_string());
    }
    let Ok(manager) = bus::proxy(SERVER, SERVER_PATH, MANAGER).await else {
        return false;
    };
    manager.call_method("RegisterWatcher", &()).await.is_ok()
}
/// Start the record and its watcher; never fails, leaves the tools off when unavailable.
pub(super) async fn start() {
    let Ok(conn) = bus::session().await else {
        return;
    };
    if !matches!(
        conn.object_server()
            .at("/NotificationWatcher", Watcher)
            .await,
        Ok(true)
    ) {
        return;
    }
    READY.store(true, Ordering::Relaxed);
    let Ok(dbus) = zbus::fdo::DBusProxy::new(&conn).await else {
        return;
    };
    let Ok(mut owners) = dbus
        .receive_name_owner_changed_with_args(&[(0, SERVER)])
        .await
    else {
        return;
    };
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface(SCREENSAVER)
        .and_then(|b| b.member("ActiveChanged"))
        .map(|b| b.build());
    let screen = match rule {
        Ok(rule) => zbus::MessageStream::for_match_rule(rule, &conn, None)
            .await
            .ok(),
        Err(_) => None,
    };
    register(&conn).await;
    if let Ok(saver) = bus::proxy(SCREENSAVER, "/ScreenSaver", SCREENSAVER).await
        && let Ok(true) = saver.call::<_, _, bool>("GetActive", &()).await
    {
        let seconds: u32 = saver.call("GetActiveTime", &()).await.unwrap_or(0);
        let _ = screen_locked(true, Some(now() - f64::from(seconds)));
    }
    if let Some(mut screen) = screen {
        tokio::spawn(async move {
            while let Some(Ok(msg)) = screen.next().await {
                if let Ok(active) = msg.body().deserialize::<bool>() {
                    let _ = screen_locked(active, None);
                }
            }
        });
    }
    while let Some(change) = owners.next().await {
        let Ok(args) = change.args() else { continue };
        if args.new_owner().is_some() {
            register(&conn).await;
        } else if let Ok(mut o) = OWNER.lock() {
            *o = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn markup_is_removed_and_entities_decoded() {
        assert_eq!(plain_text("<b>Hi</b><br/>a &amp; b &lt;3"), "Hi\na & b <3");
    }
}
