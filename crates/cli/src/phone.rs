//! `happy-bot phone …`: phone access from a terminal.
//!
//! Every action is an authenticated call to the session's `/phones` routes, the same
//! ones the Settings page uses. `pair` draws the picture code with half blocks, waits
//! for a phone, shows its check words and asks for the one confirmation. Ctrl+C or a
//! "no" closes the pairing. `relay` reads the setup code from standard input, because a
//! command line is visible to other programs. `status` prints the daemon's view as JSON.
use crate::client::{Client, Result};
use serde_json::{Value, json};
use std::io::{self, IsTerminal, Write};

fn call(c: &Client, path: &str, body: Value) -> Result<Value> {
    checked(c.request("POST", path, &body)?)
}
fn checked(reply: Value) -> Result<Value> {
    if reply["ok"] != true {
        return Err(reply["error"]
            .as_str()
            .unwrap_or("request failed")
            .to_owned()
            .into());
    }
    Ok(reply)
}
/// Two rows of the code per line of text, dark on light with a quiet border.
fn picture(rows: &[Value]) -> String {
    let size = rows.len() as i64;
    let dark = |x: i64, y: i64| {
        usize::try_from(y)
            .ok()
            .and_then(|y| rows.get(y))
            .and_then(Value::as_str)
            .and_then(|r| r.as_bytes().get(usize::try_from(x).ok()?))
            == Some(&b'1')
    };
    let mut out = String::new();
    for y in (-2..size + 2).step_by(2) {
        out.push_str("\x1b[30;107m");
        for x in -2..size + 2 {
            out.push(match (dark(x, y), dark(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out.push_str("\x1b[0m\n");
    }
    out
}
fn summary(view: &Value) -> String {
    let mut out = match view["state"].as_str().unwrap_or_default() {
        "on" => format!("Phone access is on, port {}.", view["port"]),
        "paused" => "Phone access is paused.".into(),
        "failed" => format!(
            "Phone access is not working: {}",
            view["problem"].as_str().unwrap_or_default()
        ),
        _ => "Phone access is off.".into(),
    };
    if view["enabled"] == true
        && let Some(command) = view["firewall"]["command"].as_str()
    {
        out.push_str(&format!(
            "\nThis computer runs {}. To let phones in, run:\n  {command}",
            view["firewall"]["name"].as_str().unwrap_or("a firewall")
        ));
    }
    out
}
fn pair(c: &Client) -> Result<()> {
    if !io::stdin().is_terminal() {
        return Err("Pairing needs a terminal, so that you can compare the words.".into());
    }
    let mut view = call(c, "/phones/pair", json!({}))?;
    let shown = view["pairing"].clone();
    println!(
        "{}\nScan this with Happy Bot on your phone, or type the code {}.\nIt works once, for five minutes.",
        picture(
            shown["qr"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
        ),
        shown["code"].as_str().unwrap_or_default()
    );
    let mut asked = false;
    loop {
        let pairing = &view["pairing"];
        match pairing["state"].as_str().unwrap_or("closed") {
            "waiting" if !asked => {
                asked = true;
                let words: Vec<_> = pairing["words"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                print!(
                    "\n“{}” ({}) wants to pair.\n\n  {}\n\nDoes the phone show the same four words? [y/N] ",
                    pairing["name"].as_str().unwrap_or_default(),
                    pairing["model"].as_str().unwrap_or_default(),
                    words.join("  ")
                );
                io::stdout().flush()?;
                let mut line = String::new();
                io::stdin().read_line(&mut line)?;
                let accept = matches!(line.trim().to_lowercase().as_str(), "y" | "yes");
                view = call(c, "/phones/pair/answer", json!({"accept":accept}))?;
                continue;
            }
            "done" => {
                println!("Paired. Change what the phone may do with “happy-bot phone allow”.");
                return Ok(());
            }
            "declined" => return Err("Declined. The phone was not paired.".into()),
            "expired" => return Err("The code ran out. Start again for a new one.".into()),
            "closed" => return Err("The pairing was closed.".into()),
            _ => {}
        }
        let seen = view["revision"].as_str().unwrap_or_default().to_owned();
        view = checked(c.request("GET", &format!("/phones/wait?seen={seen}"), &Value::Null)?)?;
    }
}
fn setup_code() -> Result<String> {
    if io::stdin().is_terminal() {
        print!("Paste the setup code of your relay: ");
        io::stdout().flush()?;
    }
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}
/// Shows the steps of a test. The daemon keeps only what passed, or an address with
/// `anyway`.
fn tested(c: &Client, path: &str, body: Value) -> Result<()> {
    let anyway = body["anyway"] == true;
    let view = call(c, path, body)?;
    for step in view["test"]["steps"].as_array().into_iter().flatten() {
        println!(
            "{} {}: {}",
            if step["ok"] == true {
                "ok    "
            } else {
                "failed"
            },
            step["name"].as_str().unwrap_or_default(),
            step["detail"].as_str().unwrap_or_default()
        );
    }
    if view["test"]["ok"] == true {
        println!("Everything worked. Paired phones learn about it when they next connect.");
    } else if anyway {
        println!("Kept anyway. Paired phones learn about it when they next connect.");
    } else {
        return Err("Not every step worked, so nothing was changed.".into());
    }
    Ok(())
}
pub fn run(c: &Client, args: &[String]) -> Result<()> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let view = match args.as_slice() {
        ["status"] => {
            let mut view = checked(c.request("GET", "/phones", &Value::Null)?)?;
            // The code is for the person who opened the pairing, not for a log.
            if let Some(view) = view.as_object_mut() {
                view.remove("pairing");
                view.remove("revision");
            }
            println!("{}", serde_json::to_string_pretty(&view)?);
            return Ok(());
        }
        ["on"] => call(c, "/phones", json!({"enabled":true}))?,
        ["off"] => call(c, "/phones", json!({"enabled":false}))?,
        ["pause"] => call(c, "/phones", json!({"pause_minutes":-1}))?,
        ["pause", minutes] => call(
            c,
            "/phones",
            json!({"pause_minutes":minutes.parse::<u16>()?}),
        )?,
        ["resume"] => call(c, "/phones", json!({"pause_minutes":0}))?,
        ["pair"] => return pair(c),
        ["allow", id, what, state @ ("on" | "off")] => {
            call(
                c,
                "/phones/update",
                json!({"id":id,"permissions":{*what:*state == "on"}}),
            )?;
            println!("Saved.");
            return Ok(());
        }
        ["relay", "off"] => {
            call(c, "/phones/relay/remove", json!({}))?;
            println!("Removed. Phones no longer use the relay.");
            return Ok(());
        }
        ["address", "off"] => {
            call(c, "/phones/address", json!({"address":""}))?;
            println!("Removed. Phones no longer use that address.");
            return Ok(());
        }
        // A setup code is a secret, so it is asked for and never part of the command.
        ["relay"] => return tested(c, "/phones/relay", json!({"code":setup_code()?})),
        ["relay", "test"] => return tested(c, "/phones/relay", json!({})),
        ["address", address] => {
            return tested(c, "/phones/address", json!({"address":address}));
        }
        ["address", address, "anyway"] => {
            let body = json!({"address":address,"anyway":true});
            return tested(c, "/phones/address", body);
        }
        ["remove", id] => {
            call(c, "/phones/remove", json!({"id":id}))?;
            println!("Removed. That phone can no longer connect.");
            return Ok(());
        }
        _ => return Err(crate::USAGE.into()),
    };
    // The listener follows the switch a moment later.
    let mut view = view;
    if view["enabled"] == true && view["state"] == "off" {
        let seen = view["revision"].as_str().unwrap_or_default().to_owned();
        view = checked(c.request("GET", &format!("/phones/wait?seen={seen}"), &Value::Null)?)?;
    }
    println!("{}", summary(&view));
    Ok(())
}
