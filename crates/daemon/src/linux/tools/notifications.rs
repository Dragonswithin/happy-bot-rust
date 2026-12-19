//! Notification tools: "what did I miss?" and opening one, from the record
//! kept by `notices.rs`. They are offered only while the watcher is
//! registered with the desktop's notification server (`notices::ready`).
//!
//! `recent_notifications` lists what arrived while the user was away (since
//! the last screen lock, when that ended within `AWAY_RECENT_HOURS`, else the
//! last hour) or in the last `hours`, grouped by app with ids and buttons.
//! `open_notification` presses the default action or a named button while the
//! notification is still shown; for plain opening, once it has gone, it starts
//! the notification's application from its desktop entry with `gio launch`.
//! `classify` makes a button whose label looks irreversible or sends something
//! `danger` before approval.
use super::super::{api::Result, notices};
use super::windows::{failure, text};
use chrono::{Local, TimeZone};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub(super) const NAMES: &[&str] = &["recent_notifications", "open_notification"];
const AWAY_RECENT_HOURS: f64 = 2.0;
const DEFAULT_HOURS: f64 = 1.0;
const MAX_LISTED: usize = 60;
const OPEN_WORDS: &[&str] = &["default", "open", "show", "view"];
static RISKY_BUTTON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)delete|remove|trash|decline|reject|block|spam|unsubscribe|report|send|pay|accept|install|update|restart|reboot|shut").unwrap()
});

fn clock(moment: f64, now: f64) -> String {
    let at = |t: f64| Local.timestamp_opt(t as i64, 0).single();
    match (at(moment), at(now)) {
        (Some(when), Some(today)) if when.date_naive() == today.date_naive() => {
            when.format("%H:%M").to_string()
        }
        (Some(when), _) => when.format("%a %d %b %H:%M").to_string(),
        _ => String::new(),
    }
}
fn ago(seconds: f64) -> String {
    let minutes = (seconds / 60.0) as i64;
    if minutes < 120 {
        format!("{minutes} min ago")
    } else {
        format!("{} h {} min ago", minutes / 60, minutes % 60)
    }
}
/// Python's `{hours:g}`.
fn general(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}
fn period(hours: &Value, now: f64) -> Result<(f64, String)> {
    let given = match hours {
        Value::Null => None,
        Value::String(s) if s.is_empty() => None,
        Value::Number(n) => n.as_f64(),
        Value::String(s) => Some(
            s.trim()
                .parse::<f64>()
                .map_err(|_| failure("'hours' must be a number"))?,
        ),
        _ => return Err(failure("'hours' must be a number")),
    };
    if let Some(h) = given {
        let max = notices::MAX_AGE / 3600.0;
        if !(h > 0.0 && h <= max) {
            return Err(failure(format!(
                "'hours' must be more than 0 and at most {}",
                max as i64
            )));
        }
        return Ok((now - h * 3600.0, format!("In the last {} h", general(h))));
    }
    if let Some((locked, unlocked)) = notices::away_period()
        && unlocked.is_none_or(|u| now - u <= AWAY_RECENT_HOURS * 3600.0)
    {
        let still = if unlocked.is_none() {
            " (still locked)"
        } else {
            ""
        };
        return Ok((
            locked,
            format!(
                "Since the screen locked at {}, {}{still}",
                clock(locked, now),
                ago(now - locked)
            ),
        ));
    }
    Ok((
        now - DEFAULT_HOURS * 3600.0,
        "In the last 1 h (the screen has not been locked lately)".into(),
    ))
}
fn actions(e: &Value) -> Vec<(String, String)> {
    e["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| (text(&p[0]), text(&p[1])))
        .collect()
}
fn line(e: &Value, now: f64) -> String {
    let body = text(&e["body"]);
    let raw = if body.is_empty() {
        text(&e["summary"])
    } else {
        format!("{}: {body}", text(&e["summary"]))
    };
    let joined = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let buttons: Vec<String> = actions(e)
        .into_iter()
        .filter(|(k, l)| k != "default" && !l.is_empty())
        .map(|(_, l)| l)
        .collect();
    let mut extras = vec![];
    if !buttons.is_empty() {
        extras.push(format!("buttons: {}", buttons.join(", ")));
    }
    if e["closed"] == true {
        extras.push("dismissed".into());
    }
    format!(
        "  [{}] {} {}{}",
        text(&e["id"]),
        clock(e["time"].as_f64().unwrap_or(0.0), now),
        joined.chars().take(400).collect::<String>(),
        if extras.is_empty() {
            String::new()
        } else {
            format!(" ({})", extras.join("; "))
        }
    )
}
fn recent(a: &Value) -> Result<String> {
    let now = notices::now();
    let (since, head) = period(&a["hours"], now)?;
    let app = text(&a["app"]).trim().to_lowercase();
    let words: Vec<String> = text(&a["words"])
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let found: Vec<Value> = notices::entries(since)
        .into_iter()
        .filter(|e| {
            (app.is_empty()
                || text(&e["app"]).to_lowercase().contains(&app)
                || text(&e["desktop_entry"]).to_lowercase().contains(&app))
                && words.iter().all(|w| {
                    format!(
                        "{} {} {}",
                        text(&e["app"]),
                        text(&e["summary"]),
                        text(&e["body"])
                    )
                    .to_lowercase()
                    .contains(w)
                })
        })
        .collect();
    let include = a["include_dismissed"] == true;
    let dismissed = found.iter().filter(|e| e["closed"] == true).count();
    let shown: Vec<&Value> = found
        .iter()
        .filter(|e| include || e["closed"] != true)
        .collect();
    let mut groups: Vec<(String, Vec<&Value>)> = vec![];
    for e in &shown[shown.len().saturating_sub(MAX_LISTED)..] {
        let name = text(&e["app"]);
        match groups.iter_mut().find(|g| g.0 == name) {
            Some(g) => g.1.push(e),
            None => groups.push((name, vec![e])),
        }
    }
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    let mut lines = vec![format!(
        "{head}: {} notification{}{}",
        shown.len(),
        plural(shown.len()),
        if groups.is_empty() {
            ".".into()
        } else {
            format!(" from {} app{}.", groups.len(), plural(groups.len()))
        }
    )];
    groups.sort_by_key(|g| std::cmp::Reverse(g.1.len()));
    for (name, items) in &groups {
        lines.push(format!("{name} ({}):", items.len()));
        lines.extend(items.iter().map(|e| line(e, now)));
    }
    if shown.len() > MAX_LISTED {
        lines.push(format!(
            "[{} older ones left out; narrow with app, words or hours]",
            shown.len() - MAX_LISTED
        ));
    }
    if dismissed > 0 && !include {
        lines.push(format!(
            "{dismissed} more were already dismissed (include_dismissed lists them)."
        ));
    }
    Ok(lines.join("\n"))
}
fn entry(a: &Value) -> Result<Value> {
    let id = text(&a["id"]).trim().to_owned();
    notices::find(&id).ok_or_else(|| {
        failure(format!(
            "no notification '{id}'; use recent_notifications for the ids"
        ))
    })
}
/// `(key, label)` of the requested button, or of the default action when none is named.
fn button(e: &Value, wanted: &str) -> Option<(String, String)> {
    let wanted = wanted.trim().to_lowercase();
    let list = actions(e);
    if let Some(found) = list.iter().find(|(k, l)| {
        !wanted.is_empty() && (wanted == k.to_lowercase() || wanted == l.to_lowercase())
            || wanted.is_empty() && k == "default"
    }) {
        return Some(found.clone());
    }
    if !wanted.is_empty()
        && let Some(found) = list
            .iter()
            .find(|(_, l)| l.to_lowercase().contains(&wanted))
    {
        return Some(found.clone());
    }
    if OPEN_WORDS.contains(&wanted.as_str()) {
        return list.into_iter().find(|(k, _)| k == "default");
    }
    None
}
pub(super) fn classify(a: &Value) -> Option<&'static str> {
    let e = entry(a).ok()?;
    let (k, l) = button(&e, &text(&a["button"]))?;
    RISKY_BUTTON
        .is_match(if l.is_empty() { &k } else { &l })
        .then_some("danger")
}
/// Start an application by its desktop entry id, as the reference's launcher does.
async fn launch(id: &str) -> Result<String> {
    let mut dirs = vec![happy_bot_platform::data_root()];
    let shared = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let shared = if shared.is_empty() {
        "/usr/local/share:/usr/share".into()
    } else {
        shared
    };
    dirs.extend(
        shared
            .split(':')
            .filter(|d| !d.is_empty())
            .map(std::path::PathBuf::from),
    );
    let file = dirs
        .iter()
        .map(|d| d.join("applications").join(format!("{id}.desktop")))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            failure(format!(
                "no installed application matches '{id}'. Use list_applications to see what exists."
            ))
        })?;
    let name = std::fs::read_to_string(&file)
        .unwrap_or_default()
        .lines()
        .find_map(|l| l.strip_prefix("Name=").map(str::to_owned))
        .unwrap_or_else(|| id.to_owned());
    let gio = happy_bot_platform::files::program("gio").ok_or_else(|| {
        failure("the 'gio' command is not installed, so applications cannot be started")
    })?;
    let mut cmd = std::process::Command::new(gio);
    cmd.arg("launch").arg(&file);
    super::super::actions::launch(cmd)
        .await
        .map_err(|_| failure(format!("could not start {name}")))?;
    Ok(format!("Started {name}."))
}
async fn open(a: &Value) -> Result<String> {
    let e = entry(a)?;
    let wanted = text(&a["button"]);
    let chosen = button(&e, &wanted);
    let opening =
        wanted.trim().is_empty() || OPEN_WORDS.contains(&wanted.trim().to_lowercase().as_str());
    let (app, summary) = (text(&e["app"]), text(&e["summary"]));
    let Some((key, label)) = chosen else {
        if !opening {
            let labels: Vec<String> = actions(&e)
                .into_iter()
                .filter(|(k, _)| k != "default")
                .map(|(_, l)| l)
                .collect();
            return Err(failure(format!(
                "that notification has no button '{wanted}' (its buttons: {})",
                if labels.is_empty() {
                    "none".into()
                } else {
                    labels.join(", ")
                }
            )));
        }
        return fallback(&e).await;
    };
    match notices::press(&e, &key).await {
        Ok(()) => Ok(format!(
            "Pressed \"{}\" on {app}'s notification \"{summary}\".",
            if label.is_empty() { "Open" } else { &label }
        )),
        Err(error) if !opening => Err(error),
        Err(_) => fallback(&e).await,
    }
}
async fn fallback(e: &Value) -> Result<String> {
    let desktop = text(&e["desktop_entry"]);
    if desktop.is_empty() {
        return Err(failure(format!(
            "{}'s notification has nothing to open, and its app is not known",
            text(&e["app"])
        )));
    }
    Ok(launch(&desktop).await?
        + " (the notification itself could no longer be opened, so its app was started)")
}
pub(super) async fn run(name: &str, a: &Value) -> Result<String> {
    if !notices::ready() {
        return Err(failure(
            "Happy Bot is not following the desktop's notifications",
        ));
    }
    match name {
        "recent_notifications" => recent(a),
        _ => open(a).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn buttons_and_risk_follow_labels() {
        let e = json!({"actions":[["default",""],["reply","Reply"],["del","Delete"]]});
        assert_eq!(button(&e, "").unwrap().0, "default");
        assert_eq!(button(&e, "open").unwrap().0, "default");
        assert_eq!(button(&e, "delete").unwrap().0, "del");
        assert_eq!(button(&e, "rep").unwrap().0, "reply");
        assert!(button(&e, "archive").is_none());
        assert_eq!(general(1.5), "1.5");
        assert_eq!(general(2.0), "2");
        assert_eq!(ago(150.0 * 60.0), "2 h 30 min ago");
    }
}
