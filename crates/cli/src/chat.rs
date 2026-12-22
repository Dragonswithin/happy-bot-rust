use super::client::{Client, Result};
use serde_json::json;
use std::io::{self, IsTerminal, Write};

pub fn valid_id(id: &str) -> bool {
    (4..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
pub fn ask(client: &Client, args: &[String]) -> Result<()> {
    let mut data = json!({});
    let mut words = vec![];
    let mut json = false;
    let mut options = true;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if !options {
            words.push(arg.as_str());
            continue;
        }
        match arg.as_str() {
            "--" => options = false,
            "--model" | "--conversation" | "--workspace" => {
                let key = if arg == "--conversation" {
                    "conversation_id"
                } else {
                    &arg[2..]
                };
                data[key] = args.next().ok_or("missing option value")?.as_str().into();
            }
            "--dry-run" | "--ephemeral" | "--background" | "--notify" => {
                data[arg[2..].replace('-', "_")] = true.into()
            }
            "--json" => json = true,
            other if other.starts_with("--") => return Err("unknown ask option".into()),
            word => words.push(word),
        }
    }
    if words.is_empty() {
        return Err("enter your request after ask".into());
    }
    data["message"] = words.join(" ").into();
    let mut last_error = None;
    let mut text = String::new();
    client.ask(&data, |event| {
        if json {
            println!("{event}");
            io::stdout().flush()?;
        }
        match event["type"].as_str().unwrap_or_default() {
            "text_delta" => {
                let part = event["text"].as_str().unwrap_or_default();
                text.push_str(part);
                if !json {
                    print!("{part}");
                    io::stdout().flush()?;
                }
            }
            "notice" if !json => eprintln!("{}", event["message"].as_str().unwrap_or_default()),
            "approval_required" => {
                let mut choice = String::new();
                if !json && io::stdin().is_terminal() {
                    eprintln!(
                        "{}\n{}",
                        event["summary"].as_str().unwrap_or_default(),
                        event["detail"].as_str().unwrap_or_default()
                    );
                    eprint!("Allow once? [y/N] ");
                    io::stderr().flush()?;
                    io::stdin().read_line(&mut choice)?;
                }
                let decision = if matches!(choice.trim(), "y" | "yes" | "Y") {
                    "allow"
                } else {
                    "deny"
                };
                client.request(
                    "POST",
                    "/approve",
                    &json!({"id":event["id"],"decision":decision}),
                )?;
            }
            "done" if event["incomplete"] == true || !event["unconfirmed_call_id"].is_null() => {
                last_error = Some(
                    event["message"]
                        .as_str()
                        .unwrap_or("Incomplete reply.")
                        .to_owned(),
                );
            }
            "error" => {
                last_error = Some(
                    event["message"]
                        .as_str()
                        .unwrap_or("request failed")
                        .to_string(),
                )
            }
            _ => (),
        }
        Ok(())
    })?;
    if !json && !text.is_empty() && !text.ends_with('\n') {
        println!();
    }
    if let Some(err) = last_error {
        return Err(err.into());
    }
    if data["notify"] == true && !text.is_empty() {
        notify(&text)?;
    }
    Ok(())
}
#[cfg(unix)]
fn notify(text: &str) -> Result<()> {
    std::process::Command::new("notify-send")
        .args([
            "--",
            "Happy Bot",
            &text.chars().take(800).collect::<String>(),
        ])
        .status()?;
    Ok(())
}
#[cfg(windows)]
fn notify(text: &str) -> Result<()> {
    Ok(happy_bot_platform::notice::show("Happy Bot", text, false)?)
}
