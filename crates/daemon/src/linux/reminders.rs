//! A private persistent queue serviced by the logged-in daemon. It also
//! works without a systemd user manager, and while the UI is closed.
use super::{
    Session,
    api::{Fault, Input, Result},
    platform, process, sounds, store,
};
use chrono::{DateTime, Duration, Local, NaiveDateTime, NaiveTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::Notify;

pub(super) const NAMES: &[&str] = &["set_reminder", "list_reminders", "cancel_reminder"];
static LOCK: Mutex<()> = Mutex::new(());
static CHANGED: Notify = Notify::const_new();

#[derive(Clone, Deserialize, Serialize)]
struct Item {
    id: String,
    kind: String,
    text: String,
    when: DateTime<Utc>,
}
fn path() -> PathBuf {
    platform::data_root().join("reminders.json")
}
fn read() -> Result<Vec<Item>> {
    let mut items: Vec<Item> =
        serde_json::from_value(store::json(&path(), json!([]))?).map_err(|_| store::storage())?;
    items.sort_by_key(|item| item.when);
    Ok(items)
}
fn save(items: &[Item]) -> Result<()> {
    store::save(&path(), &json!(items))?;
    CHANGED.notify_one();
    Ok(())
}
fn when(a: &Value, now: DateTime<Local>) -> Result<DateTime<Utc>> {
    let invalid = || {
        Fault::invalid("Give one local time (YYYY-MM-DD HH:MM or HH:MM) or a number of minutes.")
    };
    if a["at"].is_null() == a["in_minutes"].is_null() {
        return Err(invalid());
    }
    if !a["in_minutes"].is_null() {
        let n = a["in_minutes"]
            .as_f64()
            .filter(|v| (1.0..=525600.).contains(v))
            .ok_or_else(invalid)?;
        return Ok((now + Duration::minutes(n.round_ties_even() as i64)).with_timezone(&Utc));
    }
    let text = a["at"]
        .as_str()
        .ok_or_else(invalid)?
        .trim()
        .replace('T', " ");
    let local = if let Ok(t) = NaiveTime::parse_from_str(&text, "%H:%M") {
        let today = now.date_naive();
        (if t > now.time() {
            today
        } else {
            today.succ_opt().ok_or_else(invalid)?
        })
        .and_time(t)
    } else {
        NaiveDateTime::parse_from_str(&text, "%Y-%m-%d %H:%M").map_err(|_| invalid())?
    };
    let time = Local
        .from_local_datetime(&local)
        .earliest()
        .ok_or_else(|| Fault::invalid("That local time does not exist. Choose another time."))?;
    if time <= now {
        return Err(Fault::invalid("Choose a future time."));
    }
    Ok(time.with_timezone(&Utc))
}
fn local(item: &Item, format: &str) -> String {
    item.when.with_timezone(&Local).format(format).to_string()
}

pub(super) fn run(name: &str, a: &Value) -> Result<String> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    let mut items = read()?;
    match name {
        "set_reminder" => {
            let kind = a
                .get("kind")
                .map_or(Some("reminder"), Value::as_str)
                .filter(|v| matches!(*v, "alarm" | "reminder"))
                .ok_or_else(|| Fault::invalid("Choose an alarm or reminder."))?;
            let text = a["text"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.chars().count() <= 300 && !s.contains('\0'))
                .ok_or_else(|| Fault::invalid("Enter reminder text of up to 300 characters."))?;
            let when = when(a, Local::now())?;
            if items.len() >= 4096 {
                return Err(Fault::invalid("Too many reminders are scheduled."));
            }
            process::command("notify-send")?;
            let id = store::random_id()?[..8].to_owned();
            let heading = if kind == "alarm" { "Alarm" } else { "Reminder" };
            let item = Item {
                id: id.clone(),
                kind: kind.into(),
                text: text.into(),
                when,
            };
            let report = format!(
                "{heading} {id} set for {}: {text}",
                local(&item, "%A %d %B, %H:%M")
            );
            items.push(item);
            save(&items)?;
            Ok(report)
        }
        "list_reminders" => Ok(if items.is_empty() {
            "No reminders are set.".into()
        } else {
            items
                .iter()
                .map(|i| format!("{}  {}  {}", i.id, local(i, "%a %d %b %H:%M"), i.text))
                .collect::<Vec<_>>()
                .join("\n")
        }),
        "cancel_reminder" => {
            let index = items
                .iter()
                .position(|e| e.id == a["id"])
                .ok_or_else(|| Fault::invalid("No matching reminder is scheduled."))?;
            let item = items.remove(index);
            save(&items)?;
            Ok(format!("Cancelled the reminder: {}", item.text))
        }
        _ => Err(Fault::invalid("Unknown reminder action.")),
    }
}
pub(super) fn route(r: &Input) -> Result {
    if r.path == "/reminders/cancel" {
        let message = run("cancel_reminder", &r.body)?;
        return Ok(json!({"ok":true,"message":message}));
    }
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    Ok(
        json!({"ok":true,"reminders":read()?.iter().map(|i|json!({"id":i.id,"when":local(i,"%Y-%m-%d %H:%M"),"text":i.text,"kind":i.kind})).collect::<Vec<_>>()}),
    )
}
fn next() -> Result<Option<Item>> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    Ok(read()?.into_iter().next())
}
fn finish(id: &str) -> Result<()> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    let mut queue = read()?;
    queue.retain(|e| e.id != id);
    save(&queue)
}
pub(super) async fn deliver(s: &Session, kind: &str, text: &str) -> Result<()> {
    let title = if kind == "alarm" {
        "Happy Bot alarm"
    } else {
        "Happy Bot reminder"
    };
    process::text(
        "notify-send",
        &[
            "--app-name=Happy Bot",
            "--hint=boolean:suppress-sound:true",
            "--urgency=critical",
            "--",
            title,
            text,
        ],
    )
    .await?;
    sounds::cue(&s.settings().value.ui, kind).await;
    Ok(())
}
pub(super) async fn watch(s: Arc<Session>) {
    loop {
        let next = tokio::task::spawn_blocking(next).await;
        let mut wait = 60;
        if let Ok(Ok(Some(item))) = next {
            let remaining = (item.when - Utc::now()).num_milliseconds();
            if remaining <= 0 {
                if deliver(&s, &item.kind, &item.text).await.is_ok() && finish(&item.id).is_ok() {
                    continue;
                }
            } else {
                wait = (remaining as u64).div_ceil(1000).min(60)
            }
        }
        tokio::select! {_=CHANGED.notified()=>(),_=tokio::time::sleep(std::time::Duration::from_secs(wait))=>()}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timer_rollover_and_invalid() {
        let now = Local.with_ymd_and_hms(2026, 11, 23, 16, 30, 0).unwrap();
        assert_eq!(
            when(&json!({"at":"7:30"}), now)
                .unwrap()
                .with_timezone(&Local)
                .date_naive(),
            now.date_naive().succ_opt().unwrap()
        );
        assert_eq!(
            (when(&json!({"in_minutes":5}), now).unwrap() - now.with_timezone(&Utc)).num_seconds(),
            300
        );
        for args in [
            json!({"at":"2001-12-01 16:30"}),
            json!({"at":"25:00"}),
            json!({"in_minutes":0}),
            json!({"in_minutes":2,"at":"17:00"}),
        ] {
            assert!(when(&args, now).is_err())
        }
    }
}
