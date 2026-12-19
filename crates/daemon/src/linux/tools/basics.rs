//! Small built-in tools: time, system facts, reading a text file, remembered
//! facts, recent activity and tool usage, KDE settings, and the choice buttons.
//!
//! `resolve` turns a model path into a checked absolute path (`~`, absolute,
//! or relative to the chat's project) through `attachments::checked_path`, so
//! private stores, special filesystems and hard-linked files are refused.
//! `read_text_file` reads at most 16 MiB of UTF-8 from a line onward.
//! Remembered facts are edited in the profile under its change lock. Folder
//! listings and disk usage are in `listing`. Blocking reads run on the bounded
//! blocking pool; programs run through `process` without a shell.
use super::super::{api, platform, preferences, process};
use super::{
    Answer, Fault, Result, Turn, Value, attachments, context, json, limit, permissions, required,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const NAMES: &[&str] = &[
    "current_time",
    "system_info",
    "read_text_file",
    "remember",
    "forget",
    "recall",
    "recent_activity",
    "tool_usage",
    "read_kde_setting",
];
/// `ask_user` and `suggest_next`: the buttons card and the text the model
/// reads back (`tools/choices.py`; `context::prepare` marks a replied card
/// by these prefixes).
pub(super) fn choices(name: &str, args: &Value) -> Result<Answer> {
    let follow = name == "suggest_next";
    let question = if follow {
        String::new()
    } else {
        let question = args["question"]
            .as_str()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if question.is_empty() {
            return Err(Fault::invalid("'question' is required"));
        }
        question
    };
    let (key, least, most) = if follow {
        ("suggestions", 1, 3)
    } else {
        ("choices", 2, 4)
    };
    let Some(items) = args[key].as_array() else {
        return Err(Fault::invalid(format!(
            "'{key}' must be a list of short texts"
        )));
    };
    let mut choices = vec![];
    for item in items {
        let raw = match item {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let cleaned = raw
            .replace('|', "/")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(60)
            .collect::<String>()
            .trim()
            .to_owned();
        if !cleaned.is_empty() && !choices.contains(&cleaned) {
            choices.push(cleaned);
        }
    }
    if !(least..=most).contains(&choices.len()) {
        return Err(Fault::invalid(format!(
            "'{key}' needs {least} to {most} different short texts"
        )));
    }
    let text = format!(
        "{}\nButtons: {}\nThe buttons are on screen. The user can choose one or type their own reply.",
        if follow {
            "Suggested next: ".into()
        } else {
            format!("Asked the user: {question}")
        },
        choices.join(" | ")
    );
    Ok(Answer {
        text,
        card: Some(
            json!({"kind":"choices","question":question,"choices":choices,"follow_up":follow}),
        ),
        ..Default::default()
    })
}
pub(super) fn resolve(workspace: &str, path: &str) -> Result<PathBuf> {
    let actual = if path == "~" {
        platform::home()
    } else if let Some(relative) = path.strip_prefix("~/") {
        platform::home().join(relative)
    } else if Path::new(path).is_absolute() {
        path.into()
    } else if !workspace.is_empty() {
        Path::new(workspace).join(path)
    } else {
        return Err(Fault::invalid(
            "Use an absolute path or choose a project folder.",
        ));
    };
    attachments::checked_path(actual.to_str().unwrap_or_default())
}
fn unreadable() -> Fault {
    Fault::failed("Cannot read that file or folder. Check the path and permissions.")
}
fn read(path: &Path, args: &Value) -> Result<String> {
    let start = limit(args, "start_line", 1, 5_000_000);
    let max = limit(args, "max_chars", 8000, 40000);
    let data = happy_bot_core::read_regular(path, 16 * 1024 * 1024).map_err(|_| unreadable())?;
    let text = std::str::from_utf8(&data)
        .ok()
        .filter(|s| !s.contains('\0'))
        .ok_or_else(|| Fault::invalid("Choose a UTF-8 text file."))?;
    let offset = text
        .split_inclusive('\n')
        .take(start - 1)
        .map(str::len)
        .sum::<usize>();
    Ok(text[offset..].chars().take(max).collect())
}
fn memory(turn: &Turn, name: &str, args: &Value) -> Result<String> {
    let config = &turn.session.settings().value;
    if name == "recall" {
        let facts = context::facts(config, true);
        if facts.is_empty() {
            return Ok("Nothing is remembered yet.".into());
        }
        return Ok(facts
            .iter()
            .map(|t| format!("- {t}"))
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let mut reply = String::new();
    turn.session.profile().change(|value| {
        let agent = &mut value["agent"];
        let display = |item: &Value| {
            item.get("text")
                .unwrap_or(item)
                .as_str()
                .unwrap_or_default()
                .to_lowercase()
        };
        if name == "remember" {
            let fact = required(args, "fact")?;
            if agent["remembered_facts"]
                .as_array()
                .is_some_and(|facts| facts.iter().any(|f| display(f) == fact.to_lowercase()))
            {
                reply = "That is already remembered.".into();
            } else {
                preferences::edit_fact(
                    agent,
                    &json!({"action":"add","fact":fact,"local_only":true}),
                )?;
                reply = "Saved in Behaviour → Remembered facts.".into();
            }
        } else {
            let about = required(args, "about")?.to_lowercase();
            if about.chars().count() < 3 {
                return Err(Fault::invalid(
                    "Enter at least three characters from a remembered fact.",
                ));
            }
            let mut removed = 0;
            if let Some(list) = agent["remembered_facts"].as_array_mut() {
                let old = list.len();
                list.retain(|v| !display(v).contains(&about));
                removed = old - list.len();
            }
            reply = format!("Forgot {removed} fact(s).");
        }
        Ok(())
    })?;
    Ok(reply)
}
pub(super) async fn run(turn: &Turn, name: &str, args: &Value) -> Result<Answer> {
    let text = match name {
        "current_time" => chrono::Local::now()
            .format("%A, %d %B %Y, %H:%M:%S %Z (UTC%z)")
            .to_string(),
        "read_text_file" => {
            let path = resolve(&turn.chat.workspace, required(args, "path")?)?;
            let args = args.clone();
            api::blocking(move || read(&path, &args)).await?
        }
        "system_info" => {
            let os = fs::read_to_string("/etc/os-release").unwrap_or_default();
            let name = os
                .lines()
                .find_map(|s| s.strip_prefix("PRETTY_NAME="))
                .unwrap_or_default()
                .trim_matches('"');
            let cpu = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
            let model = cpu
                .lines()
                .find_map(|s| s.strip_prefix("model name").and_then(|s| s.split_once(':')))
                .map(|(_, s)| s.trim())
                .unwrap_or_default();
            let mem = fs::read_to_string("/proc/meminfo").unwrap_or_default();
            let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
            format!(
                "{name}\nLinux {} {}\nDesktop: {}\nCPU: {model}\n{}",
                kernel.trim(),
                std::env::consts::ARCH,
                std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
                mem.lines().take(3).collect::<Vec<_>>().join("\n")
            )
        }
        "read_kde_setting" => {
            let file = required(args, "file")?;
            if file.starts_with('.') || file.contains('/') || !file.ends_with("rc") {
                return Err(Fault::invalid("Specify a KDE configuration filename."));
            }
            process::text(
                "kreadconfig6",
                &[
                    "--file",
                    file,
                    "--group",
                    required(args, "group")?,
                    "--key",
                    required(args, "key")?,
                ],
            )
            .await?
        }
        "recent_activity" => {
            let n = limit(args, "limit", 20, 100);
            json!({"activity":permissions::activity()?.into_iter().rev().take(n).collect::<Vec<_>>(),"undo":super::super::undo::recent(n)?}).to_string()
        }
        "tool_usage" => {
            let mut counts = std::collections::BTreeMap::new();
            for entry in permissions::activity()? {
                if let Some(tool) = entry["tool"].as_str() {
                    *counts.entry(tool.to_owned()).or_insert(0) += 1;
                }
            }
            json!(counts).to_string()
        }
        "remember" | "forget" | "recall" => memory(turn, name, args)?,
        _ => return Err(Fault::invalid("That tool is unavailable.")),
    };
    Ok(text.into())
}
