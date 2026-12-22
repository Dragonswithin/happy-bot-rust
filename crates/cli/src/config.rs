//! CLI management always goes through the authenticated user session.
//! Export files are private and never overwrite an earlier backup.
use crate::client::{Client, Result};
use happy_bot_platform::disk;
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read, Write},
    path::PathBuf,
};

fn checked(reply: Value) -> Result<Value> {
    if reply["ok"] == false {
        return Err(reply["error"]
            .as_str()
            .unwrap_or("Request failed.")
            .to_owned()
            .into());
    }
    Ok(reply)
}
fn get(c: &Client, path: &str) -> Result<Value> {
    checked(c.request("GET", path, &Value::Null)?)
}
fn settings(c: &Client) -> Result<Value> {
    Ok(get(c, "/settings")?["settings"].take())
}
fn save(c: &Client, data: Value) -> Result<Value> {
    checked(c.request("PUT", "/settings", &json!({"settings":data}))?)
}
fn key() -> Result<String> {
    let mut bytes = vec![];
    io::stdin().take(65537).read_to_end(&mut bytes)?;
    if bytes.len() > 65536 {
        return Err("Key is too long.".into());
    }
    Ok(String::from_utf8(bytes)?.trim().to_owned())
}
/// Windows writes the separator the other way round as well.
fn home_relative(path: &str) -> Option<&str> {
    path.strip_prefix("~\\").filter(|_| cfg!(windows))
}
fn absolute(path: &str) -> Result<PathBuf> {
    let path = if let Some(p) = path.strip_prefix("~/").or(home_relative(path)) {
        happy_bot_platform::home().join(p)
    } else {
        PathBuf::from(path)
    };
    Ok(std::path::absolute(path)?)
}
fn backup(c: &Client, command: &str, file: &str) -> Result<Value> {
    let dest = absolute(file)?;
    if command == "import" {
        let raw = happy_bot_core::read_regular(&dest, 128 * 1024 * 1024)?;
        let data: Value = serde_json::from_slice(&raw)?;
        return c.request("POST", "/import", &json!({"data":data}));
    }
    let data = get(c, "/export")?["data"].take();
    let count = data["conversations"]
        .as_array()
        .ok_or("Backup data is missing.")?
        .len();
    let raw = serde_json::to_vec(&data)?;
    let mut output =
        disk::private(fs::OpenOptions::new().write(true).create_new(true)).open(&dest)?;
    // The chosen folder may be shared, and Windows passes that on to the file.
    if let Err(e) = disk::make_private(&dest)
        .and_then(|()| output.write_all(&raw))
        .and_then(|()| output.sync_all())
    {
        drop(output);
        let _ = fs::remove_file(dest);
        return Err(e.into());
    }
    Ok(json!({"ok":true,"file":dest,"conversations":count,"secrets_included":false}))
}
fn model_add(c: &Client, name: &str, mut args: &[String]) -> Result<Value> {
    let (mut base, mut id, mut secret, mut headers, mut window, mut vision) =
        ("", "", "".to_owned(), json!({}), 0i64, false);
    while !args.is_empty() {
        match args {
            [s, rest @ ..] if s == "--vision" => {
                vision = true;
                args = rest
            }
            [s, rest @ ..] if s == "--key-stdin" => {
                secret = key()?;
                args = rest
            }
            [s, value, rest @ ..] => {
                match s.as_str() {
                    "--url" => base = value,
                    "--model" => id = value,
                    "--header" => {
                        let (k, v) = value.split_once('=').ok_or("Use --header NAME=VALUE.")?;
                        headers[k] = v.into()
                    }
                    "--context-window" => window = value.parse()?,
                    _ => return Err(crate::USAGE.into()),
                }
                args = rest
            }
            _ => return Err(crate::USAGE.into()),
        }
    }
    if base.is_empty() {
        return Err("Set --url to the service address.".into());
    }
    let listing = c.request(
        "POST",
        "/models/probe",
        &json!({"base_url":base,"api_key":secret,"headers":headers}),
    )?;
    if listing["ok"] == false && id.is_empty() {
        return Ok(listing);
    }
    let entries = listing["models"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if id.is_empty() && entries.len() == 1 {
        id = entries[0]["id"].as_str().unwrap_or_default();
    }
    if id.is_empty() {
        return Err("Choose one model with --model ID.".into());
    }
    if let Some(entry) = entries.iter().find(|v| v["id"] == id) {
        if window == 0 {
            window = entry["context_window"].as_i64().unwrap_or(0)
        }
    } else if listing["ok"] != false {
        return Err("The service does not offer the requested model.".into());
    } else {
        eprintln!(
            "Could not list models. Saving the explicit address and model ID. Use model test to verify them."
        )
    }
    let mut doc = settings(c)?;
    let addr = listing["base_url"]
        .as_str()
        .unwrap_or_else(|| base.trim_end_matches('/'));
    doc["models"][name] = json!({"provider":"openai_compatible","model":id,"base_url":addr,"api_key":secret,"headers":headers,"vision":vision,"context_window":window});
    doc["active_model"] = name.into();
    save(c, doc)
}
fn model(c: &Client, args: &[String]) -> Result<Value> {
    match args {
        [action] if action == "list" => {
            let reply = get(c, "/settings")?;
            let doc = &reply["settings"];
            let order = reply["ranked_models"]
                .as_array()
                .or_else(|| doc["model_order"].as_array())
                .map(Vec::as_slice)
                .unwrap_or_default();
            Ok(json!({
                "ok":true,
                "model_order":order,
                "active_model":order.first().and_then(Value::as_str).unwrap_or_default(),
                "configured_order":doc["model_order"],
                "models":doc["models"]
            }))
        }
        [action, url, rest @ ..] if action == "probe" => {
            let secret = match rest {
                [] => String::new(),
                [k] if k == "--key-stdin" => key()?,
                _ => return Err(crate::USAGE.into()),
            };
            c.request(
                "POST",
                "/models/probe",
                &json!({"base_url":url,"api_key":secret}),
            )
        }
        [action, name, rest @ ..] if action == "add" => model_add(c, name, rest),
        [action, name] if action == "use" || action == "remove" => {
            let mut doc = settings(c)?;
            let models = doc["models"]
                .as_object_mut()
                .ok_or("No configured models.")?;
            if !models.contains_key(name) {
                return Err("No configured model has that name.".into());
            }
            if action == "remove" {
                models.remove(name);
                if doc["active_model"] == *name {
                    doc["active_model"] = "".into()
                }
            } else {
                doc["active_model"] = name.as_str().into();
                doc["auto_rank_models"] = false.into()
            }
            save(c, doc)
        }
        [action, rest @ ..] if action == "test" && rest.len() <= 1 => c.request(
            "POST",
            "/models/test",
            &json!({"name":rest.first().map_or("",String::as_str)}),
        ),
        [action, rest @ ..] if action == "check" && rest.len() <= 1 => {
            let names: Vec<Value> = if rest == ["--all"] {
                settings(c)?["model_order"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            } else {
                vec![json!(rest.first().map_or("", String::as_str))]
            };
            let mut reports = vec![];
            for name in names {
                reports.push(c.request("POST", "/models/check", &json!({"name":name}))?)
            }
            Ok(
                json!({"ok":reports.iter().all(|v|v["ok"]!=false),"passed":!reports.is_empty()&&reports.iter().all(|v|v["passed"]==true),"models":reports}),
            )
        }
        _ => Err(crate::USAGE.into()),
    }
}
pub fn run(c: &Client, cmd: &str, args: &[String]) -> Result<Value> {
    match (cmd, args) {
        ("model", args) => model(c, args),
        ("policy", []) => Ok(json!({"ok":true,"approval_policy":settings(c)?["approval_policy"]})),
        ("policy", [v]) if matches!(v.as_str(), "changes" | "danger" | "everything") => {
            let mut doc = settings(c)?;
            doc["approval_policy"] = json!(v);
            save(c, doc)
        }
        ("folders", [] | [_]) => {
            let data = get(c, "/settings")?;
            let keys = data["settings"]["folders"]
                .as_object()
                .into_iter()
                .flat_map(|map| map.keys())
                .collect::<Vec<_>>();
            Ok(json!({"ok":true,"folders":data["effective_folders"],"overridden":keys}))
        }
        ("folders", [name, value]) => {
            let mut data = settings(c)?;
            if value == "default" {
                data["folders"]
                    .as_object_mut()
                    .ok_or("Missing folders.")?
                    .remove(name);
            } else {
                data["folders"][name] = json!(absolute(value)?)
            }
            save(c, data)
        }
        ("export" | "import", [file]) => backup(c, cmd, file),
        _ => Err(crate::USAGE.into()),
    }
}
pub fn doctor(c: &Client) -> Result<()> {
    let report = get(c, "/check")?;
    for row in report["checks"].as_array().ok_or("No checks returned.")? {
        let label = if row["ok"] == true { "ok  " } else { "FAIL" };
        println!(
            "{label} {}  {}",
            row["name"].as_str().unwrap_or_default(),
            row["detail"].as_str().unwrap_or_default()
        );
        if let Some(fix) = row["fix"].as_str().filter(|s| !s.is_empty()) {
            println!("      {fix}")
        }
    }
    if report["healthy"] == false {
        return Err("Some setup checks need attention.".into());
    }
    Ok(())
}
