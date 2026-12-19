//! Commands started by systemd user units rather than by a person:
//! `reminder-due`, `task-reminder-due` and `routine-check`, plus `eval`.
//!
//! Units written by Happy Bot KDE (and routine units written by the Rust daemon,
//! `crates/daemon/src/linux/routines.rs`) call these with fixed arguments, so
//! the argument forms and exit codes follow the reference CLI. They run without
//! a terminal. Notifications go through `notify-send`. The alarm or reminder
//! cue, the task list and the routine settings come from the logged-in daemon
//! (`/sound/play`, `/tasks`, `/settings`); a cue is skipped when no daemon is
//! running, while the notification is still shown. `routine-check` keeps the
//! last result of each condition in `<runtime>/conditions/` so a routine runs
//! once when its condition becomes true, not on every check.
use super::{chat, client::Client, client::Result};
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Stdio},
    time::Instant,
};

/// Strip one `--` separator, as argparse accepts it before positional values.
fn positional(args: &[String]) -> Vec<&str> {
    let mut seen = false;
    args.iter()
        .filter(|a| {
            if a.as_str() == "--" && !seen {
                seen = true;
                return false;
            }
            true
        })
        .map(String::as_str)
        .collect()
}
fn title(kind: &str) -> String {
    let mut c = kind.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}
/// Show a scheduled alarm or reminder and play its cue; the exit code is notify-send's.
pub fn reminder_due(url: Option<&str>, args: &[String]) -> Result<i32> {
    let [kind, text] = positional(args)[..] else {
        return Err("usage: happy-bot reminder-due alarm|reminder [--] TEXT".into());
    };
    if !matches!(kind, "alarm" | "reminder") {
        return Err("choose alarm or reminder".into());
    }
    let shown = Command::new("notify-send")
        .args([
            "--app-name=Happy Bot",
            "--urgency=critical",
            "--hint=boolean:suppress-sound:true",
            "--icon=appointment-soon",
            "--",
            &title(kind),
            text,
        ])
        .stdin(Stdio::null())
        .status();
    if let Ok(client) = Client::discover(url) {
        let _ = client.request("POST", "/sound/play", &json!({ "event": kind }));
    }
    match shown {
        Ok(status) => Ok(status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("Could not show the scheduled {kind}: {e}");
            Ok(1)
        }
    }
}
/// Remind of a task only while it is still pending with the same due time.
pub fn task_reminder_due(url: Option<&str>, args: &[String]) -> Result<i32> {
    let [id, stamp] = positional(args)[..] else {
        return Err("usage: happy-bot task-reminder-due ID STAMP".into());
    };
    let tasks = Client::discover(url)?.request("GET", "/tasks", &Value::Null)?;
    let text = tasks["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| {
            let when = format!(
                "{} {}",
                t["due"].as_str().unwrap_or_default(),
                t["reminder"].as_str().unwrap_or_default()
            );
            t["id"] == id
                && t["done"] != true
                && t["reminder"] != ""
                && (when == stamp || format!("{when}:00") == stamp)
        })
        .and_then(|t| t["text"].as_str());
    match text {
        Some(text) => reminder_due(url, &["reminder".into(), "--".into(), text.into()]),
        None => Ok(0),
    }
}
fn output(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}
fn on_network(name: &str) -> bool {
    let wanted = name.trim().to_lowercase();
    output(
        "nmcli",
        &["-t", "-f", "NAME", "connection", "show", "--active"],
    )
    .lines()
    .any(|l| l.trim().replace("\\:", ":").to_lowercase() == wanted)
}
fn battery_below(percent: f64) -> bool {
    output("upower", &["-e"])
        .lines()
        .filter(|d| d.contains("battery_"))
        .any(|device| {
            let info = output("upower", &["-i", device.trim()]);
            let level = info.lines().find_map(|l| {
                l.trim()
                    .strip_prefix("percentage:")?
                    .trim()
                    .strip_suffix('%')?
                    .trim()
                    .parse::<f64>()
                    .ok()
            });
            info.contains("discharging") && level.is_some_and(|v| v < percent)
        })
}
/// Run a routine when its network or battery condition has just become true.
pub fn routine_check(url: Option<&str>, args: &[String]) -> Result<Value> {
    let mut kind = "";
    let mut value = "";
    let mut name = None;
    let mut it = args.iter();
    let mut options = true;
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--kind" if options => kind = it.next().ok_or("missing --kind")?,
            "--value" if options => value = it.next().ok_or("missing --value")?,
            "--" if options => options = false,
            other => name = Some(other),
        }
    }
    let (Some(name), true, false) = (
        name,
        matches!(kind, "network" | "battery"),
        value.is_empty(),
    ) else {
        return Err(
            "usage: happy-bot routine-check --kind network|battery --value VALUE NAME".into(),
        );
    };
    let client = Client::discover(url)?;
    let settings = client.request("GET", "/settings", &Value::Null)?;
    let routine = &settings["settings"]["routines"][name];
    if !routine.is_object() || routine["enabled"] == false {
        return Ok(json!({"ok":true,"result":"no such routine, or it is paused"}));
    }
    let now = if kind == "network" {
        on_network(value)
    } else {
        battery_below(
            value
                .parse()
                .map_err(|_| "the battery value must be a number")?,
        )
    };
    let folder = happy_bot_platform::runtime_root().join("conditions");
    fs::create_dir_all(&folder)?;
    let file: String = format!("{name}-{kind}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let state = folder.join(file + ".state");
    let before = fs::read_to_string(&state).is_ok_and(|t| t.trim() == "true");
    fs::write(&state, if now { "true" } else { "false" })?;
    let result = if now && !before {
        let request = routine["request"].as_str().unwrap_or_default();
        chat::ask(
            &client,
            &[
                "--background".into(),
                "--notify".into(),
                "--".into(),
                request.into(),
            ],
        )?;
        "ran"
    } else if now {
        "still true"
    } else {
        "not true"
    };
    Ok(json!({"ok":true,"result":result}))
}

/// Everyday dry-run requests and the tools a good answer uses (reference `evaluation.py`).
const SCENARIOS: &[(&str, &[&str], &str)] = &[
    ("What time is it?", &["current_time"], "digit"),
    (
        "What is on my clipboard?",
        &["clipboard_text", "clipboard_history"],
        "",
    ),
    (
        "Which window am I working in?",
        &["active_window", "list_windows"],
        "",
    ),
    (
        "How full is my main disk?",
        &["disk_usage", "list_drives", "run_command", "system_info"],
        "",
    ),
    (
        "Which files did I use most recently?",
        &["recent_files"],
        "",
    ),
    ("Is anything playing music right now?", &["now_playing"], ""),
    (
        "Find documents about the roadmap on my computer.",
        &["search_files", "find_files", "list_directory"],
        "",
    ),
    (
        "What did you change on my computer today?",
        &["recent_activity"],
        "",
    ),
];
/// Send each scenario as a dry run in a throwaway chat; exit 1 unless all pass.
pub fn eval(url: Option<&str>, args: &[String]) -> Result<i32> {
    let model = match args {
        [] => "",
        [flag, m] if flag == "--model" => m.as_str(),
        _ => return Err("usage: happy-bot eval [--model NAME]".into()),
    };
    let client = Client::discover(url)?;
    let mut passed = 0;
    for (request, expected, pattern) in SCENARIOS {
        let started = Instant::now();
        let (mut tools, mut text, mut problem) = (vec![], String::new(), String::new());
        let body = json!({"message":request,"dry_run":true,"model":model,"ephemeral":true});
        if let Err(e) = client.ask(&body, |event| {
            match event["type"].as_str().unwrap_or_default() {
                "tool_call" => tools.push(event["name"].as_str().unwrap_or_default().to_owned()),
                "text_delta" => text.push_str(event["text"].as_str().unwrap_or_default()),
                "error" => {
                    problem = event["message"].as_str().unwrap_or("error").to_owned();
                }
                _ => (),
            }
            Ok(())
        }) {
            problem = e.to_string();
        }
        if problem.is_empty() && !tools.iter().any(|t| expected.contains(&t.as_str())) {
            let mut names = expected.to_vec();
            names.sort();
            problem = format!("did not use {}", names.join(" or "));
        }
        if problem.is_empty() && *pattern == "digit" && !text.chars().any(|c| c.is_ascii_digit()) {
            problem = "the answer did not contain what was expected".into();
        }
        if problem.is_empty() && text.trim().is_empty() {
            problem = "no answer".into();
        }
        let ok = problem.is_empty();
        passed += usize::from(ok);
        let used = if tools.is_empty() {
            "no tools".into()
        } else {
            tools.join(", ")
        };
        let extra = if ok {
            String::new()
        } else {
            format!("  {problem}")
        };
        println!(
            "{} {:>5.1}s  {request}  [{used}]{extra}",
            if ok { "pass" } else { "FAIL" },
            started.elapsed().as_secs_f64()
        );
    }
    println!("{passed} of {} passed", SCENARIOS.len());
    Ok(if passed == SCENARIOS.len() { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separators_and_titles() {
        let args: Vec<String> = ["reminder", "--", "-- text"].map(String::from).into();
        assert_eq!(positional(&args), ["reminder", "-- text"]);
        assert_eq!(title("alarm"), "Alarm");
    }
}
