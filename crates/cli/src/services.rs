//! `happy-bot homeassistant|immich|radicale ACTION [--delete-data]`: the
//! optional services Happy Bot set up (reference `cli.py`).
//!
//! The daemon owns the services (units, state and data), so each command is
//! one authenticated `POST /services/<name>` with `{action, delete_data}`.
//! `status` prints the service's state as JSON with a one-space indent like
//! the reference; `update` and `remove` print the daemon's sentence. A
//! refused or failed action is an error, which `main` reports with exit
//! status 1. `radicale` has no `update` and no `--delete-data`.
use crate::client::{Client, Result};
use serde_json::{Value, json};

pub fn run(client: &Client, name: &str, args: &[String]) -> Result<()> {
    let (action, delete) = match args {
        [a] => (a.as_str(), false),
        [a, flag] if flag == "--delete-data" && name != "radicale" => (a.as_str(), true),
        _ => return Err(crate::USAGE.into()),
    };
    let allowed: &[&str] = if name == "radicale" {
        &["status", "remove"]
    } else {
        &["status", "update", "remove"]
    };
    if !allowed.contains(&action) || delete && action != "remove" {
        return Err(crate::USAGE.into());
    }
    let reply = client.request(
        "POST",
        &format!("/services/{name}"),
        &json!({"action":action,"delete_data":delete}),
    )?;
    if reply["ok"] != true {
        return Err(reply["error"]
            .as_str()
            .unwrap_or("request failed")
            .to_string()
            .into());
    }
    if action == "status" {
        println!("{}", one_space(&reply["status"])?);
    } else {
        println!("{}", reply["message"].as_str().unwrap_or_default());
    }
    Ok(())
}
fn one_space(value: &Value) -> Result<String> {
    // serde_json indents by two spaces; the reference prints one.
    Ok(serde_json::to_string_pretty(value)?
        .lines()
        .map(|line| {
            let depth = line.len() - line.trim_start_matches(' ').len();
            format!("{}{}", " ".repeat(depth / 2), &line[depth..])
        })
        .collect::<Vec<_>>()
        .join("\n"))
}
