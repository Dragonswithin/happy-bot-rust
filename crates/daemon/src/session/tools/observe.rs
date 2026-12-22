//! Observe tools: a download's origin, recently used files, and literal text inside a project.
//!
//! Port of `file_origin` and `recent_files` (Happy Bot KDE `tools/finding.py`)
//! and `search_project` (`tools/project_search.py`). All only read.
//! `file_origin` reads the extended attributes browsers set
//! (`user.xdg.origin.url`, `user.xdg.referrer.url`). `recent_files` reads the
//! desktop's `recently-used.xbel` (written by KDE and GTK apps) newest first and
//! leaves out Happy Bot's private stores. `search_project` runs ripgrep with
//! fixed strings and smart case in the chosen folder (or the chat's project),
//! stops after 15 matches or 10 seconds, skips private members and returns the
//! matches as JSON with a `project_matches` card, staying under the result
//! limit; a missing ripgrep is reported as unavailable.
//!
//! Blocking: the xbel parse runs on the blocking pool; ripgrep is a killed-on-
//! drop child read line by line.
use super::{Answer, Fault, Result, Value, gate, paths, required};
use serde_json::json;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::io::{AsyncBufReadExt, BufReader};

pub(super) const NAMES: &[&str] = &["file_origin", "recent_files", "search_project"];
const MAX_LISTED: usize = 40;

fn origin(path: &Path) -> String {
    let mut found = vec![];
    for name in ["user.xdg.origin.url", "user.xdg.referrer.url"] {
        let mut buffer = vec![0u8; 8192];
        if let Ok(size) = rustix::fs::getxattr(path, name, &mut buffer[..]) {
            let label = name.split('.').rev().nth(1).unwrap_or(name);
            found.push(format!(
                "{label}: {}",
                String::from_utf8_lossy(&buffer[..size])
            ));
        }
    }
    if found.is_empty() {
        "The file does not record where it came from.".into()
    } else {
        found.join("\n")
    }
}
fn recent(args: &Value) -> String {
    let store = paths::data_home().join("recently-used.xbel");
    let Ok(Some(bytes)) = crate::session::store::bytes(&store, 32 * 1024 * 1024) else {
        return "No record of recently used files.".into();
    };
    let text = String::from_utf8_lossy(&bytes);
    let Ok(doc) = roxmltree::Document::parse(&text) else {
        return "No record of recently used files.".into();
    };
    let wanted = args["contains"].as_str().unwrap_or("").to_lowercase();
    let mut items = vec![];
    for mark in doc.descendants().filter(|n| n.has_tag_name("bookmark")) {
        let Some(href) = mark
            .attribute("href")
            .and_then(|h| h.strip_prefix("file://"))
        else {
            continue;
        };
        let path = url::Url::parse(&format!("file://{href}"))
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .unwrap_or_else(|| href.into());
        let shown = path.display().to_string();
        if !wanted.is_empty() && !shown.to_lowercase().contains(&wanted)
            || paths::checked(&path, false).is_err_and(|e| e.message.contains("private"))
        {
            continue;
        }
        let when = mark
            .attribute("modified")
            .or_else(|| mark.attribute("visited"))
            .unwrap_or("");
        items.push((when.to_owned(), shown, path));
    }
    items.sort_by(|a, b| b.cmp(a));
    let lines: Vec<_> = items
        .iter()
        .take(MAX_LISTED)
        .map(|(when, shown, path)| {
            let when: String = when.chars().take(16).collect::<String>().replace('T', " ");
            let gone = if path.exists() {
                ""
            } else {
                "  (no longer there)"
            };
            format!("{when}  {shown}{gone}")
        })
        .collect();
    if lines.is_empty() {
        "No recently used file matches.".into()
    } else {
        lines.join("\n")
    }
}
async fn search(ws: &str, args: &Value) -> Result<Answer> {
    let choose = || Fault::invalid("Choose a project folder and enter the text to find.");
    let folder = args["folder"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(".");
    let root =
        paths::path(ws, folder).map_err(|e| if e.code == "denied" { e } else { choose() })?;
    let needle = args["text"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(choose)?;
    if !root.is_dir() {
        return Err(choose());
    }
    let rg = crate::session::platform::files::program("rg")
        .ok_or_else(|| Fault::new("unavailable", "Install ripgrep to search inside a project."))?;
    let mut child = tokio::process::Command::new(rg)
        .args([
            "--no-config",
            "--json",
            "--fixed-strings",
            "--smart-case",
            "--max-filesize",
            "2M",
            "--",
            needle,
            ".",
        ])
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Fault::failed("Could not start the project search."))?;
    let mut lines = BufReader::new(child.stdout.take().ok_or_else(choose)?).lines();
    let mut matches = vec![];
    let finished = tokio::time::timeout(Duration::from_secs(10), async {
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if event["type"] != "match" {
                continue;
            }
            let data = &event["data"];
            let Some(name) = data["path"]["text"].as_str() else {
                continue;
            };
            let path = paths::absolute(&root.to_string_lossy(), name)?;
            if paths::checked(&path, false).is_err() {
                continue;
            }
            let text: String = data["lines"]["text"]
                .as_str()
                .unwrap_or("")
                .trim()
                .chars()
                .take(160)
                .collect();
            matches.push(json!({"path":path,"line":data["line_number"],"text":text}));
            if matches.len() == 15 {
                return Ok(None);
            }
        }
        Ok::<_, Fault>(child.wait().await.ok().and_then(|s| s.code()))
    })
    .await;
    let status = match finished {
        Ok(result) => result?,
        Err(_) => {
            return Err(Fault::new(
                "timeout",
                "Project search did not finish. Try a smaller folder.",
            ));
        }
    };
    if !matches!(status, None | Some(0) | Some(1)) {
        return Err(Fault::failed(
            "Project search did not finish. Try a smaller folder.",
        ));
    }
    while !matches.is_empty() {
        let value = serde_json::to_string(&matches).unwrap_or_default();
        if value.chars().count() <= 7800 {
            return Ok(Answer {
                text: value,
                card: Some(json!({"kind":"project_matches","matches":matches})),
                ..Default::default()
            });
        }
        matches.pop();
    }
    Ok(if status == Some(1) {
        format!("No matching text in {}. This search checks file contents. It does not establish whether a filename exists. If looking for a file by name, use list_directory on the relevant folder before reporting it missing.", root.display())
    } else {
        "[]".into()
    }
    .into())
}
pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<Answer> {
    match name {
        "file_origin" => {
            let path = paths::path(ws, required(args, "path")?)?;
            if !paths::present(&path) {
                return Err(Fault::missing(format!("{} does not exist", path.display())));
            }
            Ok(gate::work(move || Ok(origin(&path))).await?.into())
        }
        "recent_files" => {
            let args = args.clone();
            Ok(gate::work(move || Ok(recent(&args))).await?.into())
        }
        _ => search(ws, args).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_without_attributes_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("download.pdf");
        std::fs::write(&file, "x").unwrap();
        let text = origin(&file);
        if rustix::fs::setxattr(
            &file,
            "user.xdg.origin.url",
            b"https://example.org/d.pdf",
            rustix::fs::XattrFlags::empty(),
        )
        .is_ok()
        {
            assert_eq!(origin(&file), "origin: https://example.org/d.pdf");
        } else {
            assert_eq!(text, "The file does not record where it came from.");
        }
    }
}
