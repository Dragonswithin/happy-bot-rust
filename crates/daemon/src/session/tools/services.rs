//! The system journal and the user's own systemd services and timers.
//!
//! Port of `read_journal`, `user_services` and `user_service_action` from Happy
//! Bot KDE `tools/developer.py`. `read_journal` runs `journalctl` for this boot
//! or a validated time window, at most 120 lines, with an optional priority
//! and case-insensitive text filter; a named unit is read as a system unit and
//! then as a user unit unless `user_unit` says which. `user_services` lists the
//! running and failed `systemctl --user` services and the user's timers with
//! the unit each starts and its next run. `user_service_action` starts, stops,
//! restarts or shows one user service; system units need root and stay behind
//! the external broker. Unit names are validated before any program runs. A
//! missing program is unavailable; systemctl's own error is the failure.
use super::{Fault, Result, Value, gate};
use regex::Regex;
use std::sync::LazyLock;

pub(super) const NAMES: &[&str] = &["read_journal", "user_services", "user_service_action"];
const MAX_LINES: usize = 120;
static UNIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9@:._-]{1,120}$").expect("unit pattern"));
static SINCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:[0-9: -]{4,19}|today|yesterday|-?\d+ ?(?:min|h|hours?|days?) ago)$")
        .expect("since pattern")
});
fn text(out: &crate::session::process::Output) -> String {
    let body = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    };
    String::from_utf8_lossy(body).trim().to_owned()
}
async fn journal(args: &Value) -> Result<String> {
    let lines = args["lines"]
        .as_i64()
        .filter(|n| *n > 0)
        .unwrap_or(80)
        .min(MAX_LINES as i64)
        .to_string();
    let mut base: Vec<String> = ["--no-pager", "-o", "short-iso", "-n", &lines]
        .map(String::from)
        .to_vec();
    let since = args["since"].as_str().unwrap_or("").trim().to_owned();
    if since.is_empty() {
        base.push("-b".into());
    } else {
        if !SINCE.is_match(&since) {
            return Err(Fault::invalid(
                "'since' must be like 2026-11-23 14:00, today, yesterday or '2h ago'",
            ));
        }
        base.extend(["--since".into(), since]);
    }
    let unit = args["unit"].as_str().unwrap_or("").trim().to_owned();
    if !unit.is_empty() && !UNIT.is_match(&unit) {
        return Err(Fault::invalid("'unit' must be a unit name"));
    }
    let mut filters = vec![];
    if let Some(priority) = args["priority"].as_str().filter(|p| !p.is_empty()) {
        if ![
            "emerg", "alert", "crit", "err", "warning", "notice", "info", "debug",
        ]
        .contains(&priority)
        {
            return Err(Fault::invalid(
                "'priority' must be err, warning, notice, info, ...",
            ));
        }
        filters.extend(["-p".to_owned(), priority.to_owned()]);
    }
    if let Some(grep) = args["contains"]
        .as_str()
        .map(str::trim)
        .filter(|g| !g.is_empty())
    {
        filters.extend([
            "--grep".to_owned(),
            grep.to_owned(),
            "--case-sensitive=false".to_owned(),
        ]);
    }
    let entries = |scope: Vec<String>| {
        let all: Vec<String> = base
            .iter()
            .cloned()
            .chain(scope)
            .chain(filters.iter().cloned())
            .collect();
        async move {
            gate::outcome("journalctl", &all, 30)
                .await
                .map(|o| text(&o))
        }
    };
    if unit.is_empty() {
        let found = entries(vec![]).await?;
        return Ok(if found.is_empty() {
            "No matching journal entries.".into()
        } else {
            found
        });
    }
    let system = vec!["-u".to_owned(), unit.clone()];
    let user = vec!["--user-unit".to_owned(), unit];
    let scopes = match args["user_unit"].as_bool() {
        Some(true) => vec![user],
        Some(false) => vec![system],
        None => vec![system, user],
    };
    let mut found = String::new();
    for scope in scopes {
        found = entries(scope).await?;
        if !found.is_empty() && found != "-- No entries --" {
            return Ok(found);
        }
    }
    Ok(if found.is_empty() {
        "No matching journal entries.".into()
    } else {
        found
    })
}
async fn timers() -> Vec<String> {
    let args = [
        "--user",
        "list-timers",
        "--all",
        "--no-pager",
        "--output=json",
    ];
    let Ok(out) = gate::outcome("systemctl", &args, 15).await else {
        return vec![];
    };
    let list: Value = if out.success {
        serde_json::from_slice(&out.stdout).unwrap_or_default()
    } else {
        Value::Null
    };
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|timer| {
            let unit = timer["unit"].as_str().filter(|u| !u.is_empty())?;
            let when = timer["next"]
                .as_f64()
                .filter(|n| *n > 0.0)
                .and_then(|n| chrono::DateTime::from_timestamp((n / 1e6) as i64, 0))
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                });
            let starts = timer["activates"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("its unit");
            Some(format!(
                "{unit} starts {starts}, {}",
                when.map_or("no run scheduled".into(), |w| format!("next run {w}"))
            ))
        })
        .collect()
}
async fn services() -> Result<String> {
    let listing = gate::checked(
        "systemctl",
        &[
            "--user",
            "list-units",
            "--type=service",
            "--all",
            "--no-pager",
            "--no-legend",
        ],
        20,
    )
    .await?;
    let failed: Vec<_> = listing.lines().filter(|l| l.contains(" failed ")).collect();
    let running: Vec<_> = listing
        .lines()
        .filter(|l| l.contains(" running "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    let timers = timers().await;
    let join = |list: &[&str], sep: &str| {
        if list.is_empty() {
            "none".to_owned()
        } else {
            list.join(sep)
        }
    };
    let mut out = format!(
        "Running: {}\nFailed: {}",
        join(&running, ", "),
        join(&failed, "\n")
    );
    if !timers.is_empty() {
        out.push_str(&format!("\nTimers:\n{}", timers.join("\n")));
    }
    Ok(out)
}
async fn service_action(args: &Value) -> Result<String> {
    let unit = args["unit"].as_str().unwrap_or("").trim().to_owned();
    let action = args["action"].as_str().unwrap_or("");
    if !["start", "stop", "restart", "status"].contains(&action) {
        return Err(Fault::invalid(
            "'action' must be start, stop, restart or status",
        ));
    }
    if !UNIT.is_match(&unit) {
        return Err(Fault::invalid("'unit' must be a unit name"));
    }
    if action == "status" {
        let out = gate::outcome(
            "systemctl",
            &["--user", "status", "--no-pager", "-n", "15", &unit],
            15,
        )
        .await?;
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    gate::checked("systemctl", &["--user", action, &unit], 60).await?;
    Ok(match action {
        "stop" => format!("Stopped {unit}."),
        "start" => format!("Started {unit}."),
        _ => format!("Restarted {unit}."),
    })
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    let text = match name {
        "read_journal" => journal(args).await?,
        "user_services" => services().await?,
        _ => service_action(args).await?,
    };
    Ok(gate::shorten(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_and_times_are_validated() {
        assert!(UNIT.is_match("plasma-plasmashell.service") && !UNIT.is_match("x; rm -rf ~"));
        for since in ["today", "2h ago", "2026-11-23 14:00", "-3 days ago"] {
            assert!(SINCE.is_match(since), "{since}");
        }
        assert!(!SINCE.is_match("--vacuum-size=1"));
    }
}
