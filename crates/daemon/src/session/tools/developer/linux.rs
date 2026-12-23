//! The developer tools with the programs of Linux: `ps` and SIGTERM, Docker or
//! Podman, `ping`, and Okular for PDF, EPUB and DjVu at a page, else Kate at a
//! line, else `xdg-open`, whose failure is reported instead of "Opened".
//!
//! A missing program is unavailable; a program's own error is the failure.
//! `windows.rs` offers the same functions, except `containers`.
use super::{Fault, Result, Value, gate};
use crate::session::platform;
use happy_bot_platform::process::detach;
use regex::Regex;
use std::{net::IpAddr, path::Path, process::Stdio, sync::LazyLock};

pub(in crate::session) const NAMES: &[&str] = &[
    "processes",
    "stop_process",
    "containers",
    "network_check",
    "open_in_editor",
];

fn text(out: &crate::session::process::Output) -> String {
    let body = if out.stdout.is_empty() {
        &out.stderr
    } else {
        &out.stdout
    };
    String::from_utf8_lossy(body).trim().to_owned()
}
/// The `count` programs that use the most memory or processor time.
pub(super) async fn processes(memory: bool, count: usize) -> Result<String> {
    let sort = if memory {
        "--sort=-%mem"
    } else {
        "--sort=-%cpu"
    };
    let listing = gate::checked("ps", &["-eo", "pid,user,%cpu,%mem,rss,comm", sort], 20).await?;
    Ok(listing
        .lines()
        .take(1 + count)
        .collect::<Vec<_>>()
        .join("\n"))
}
async fn matching(target: &str) -> Result<Vec<(i32, String)>> {
    let numeric = !target.is_empty() && target.bytes().all(|b| b.is_ascii_digit());
    let uid = platform::uid().to_string();
    let args: Vec<&str> = if numeric {
        vec!["-o", "pid=,comm=", "-p", target]
    } else {
        vec!["-u", &uid, "-o", "pid=,comm="]
    };
    let out = gate::outcome("ps", &args, 5).await?;
    let wanted = target.to_lowercase();
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (pid, name) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
            let pid: i32 = pid.parse().ok()?;
            (numeric || name.to_lowercase().contains(&wanted))
                .then(|| (pid, name.trim().to_owned()))
        })
        .collect())
}
/// Stop the user's programs with this process ID or name, but never the daemon.
pub(super) async fn stop(target: &str) -> Result<String> {
    let me = std::process::id() as i32;
    let found: Vec<_> = matching(target)
        .await?
        .into_iter()
        .filter(|(pid, _)| *pid != me)
        .collect();
    super::few(target, found.len())?;
    for (pid, _) in &found {
        match nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(*pid),
            nix::sys::signal::Signal::SIGTERM,
        ) {
            Ok(()) | Err(nix::errno::Errno::ESRCH) => {}
            Err(_) => {
                return Err(Fault::denied(format!(
                    "process {pid} belongs to another user"
                )));
            }
        }
    }
    let list: Vec<_> = found
        .iter()
        .map(|(pid, name)| format!("{name} ({pid})"))
        .collect();
    Ok(format!("Asked to stop: {}", list.join(", ")))
}
pub(super) async fn containers(args: &Value) -> Result<String> {
    let engine = ["docker", "podman"]
        .into_iter()
        .find(|e| platform::files::program(e).is_some())
        .ok_or_else(|| Fault::new("unavailable", "neither Docker nor Podman is installed"))?;
    let name = args["logs_of"].as_str().unwrap_or("").trim().to_owned();
    if name.is_empty() {
        let listed = gate::checked(
            engine,
            &[
                "ps",
                "-a",
                "--format",
                "{{.Names}}\t{{.Status}}\t{{.Image}}",
            ],
            20,
        )
        .await?;
        return Ok(if listed.is_empty() {
            "No containers.".into()
        } else {
            listed
        });
    }
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]{1,100}$").expect("container pattern"));
    if !NAME.is_match(&name) {
        return Err(Fault::invalid("'logs_of' must be a container name"));
    }
    let out = gate::outcome(engine, &["logs", "--tail", "60", &name], 20).await?;
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let all = all.trim();
    let tail: String = all
        .chars()
        .rev()
        .take(8000)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Ok(if tail.is_empty() {
        "No log output.".into()
    } else {
        tail
    })
}
/// What `ping` says about three messages.
pub(super) async fn ping(host: &str, _: IpAddr) -> Option<String> {
    let out = gate::outcome("ping", &["-c", "3", "-W", "2", host], 15)
        .await
        .ok()?;
    let summary: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains("packet loss") || l.contains("rtt"))
        .map(str::to_owned)
        .collect();
    (!summary.is_empty()).then(|| summary.join(" / "))
}
/// Open an existing file for reading or editing.
pub(super) async fn edit(path: &Path, line: Option<u64>) -> Result<String> {
    let shown = path.display().to_string();
    let lower = shown.to_lowercase();
    let document = [".pdf", ".epub", ".djvu"]
        .iter()
        .any(|e| lower.ends_with(e));
    let (program, flag) = match (
        document,
        platform::files::program("okular"),
        platform::files::program("kate"),
    ) {
        (true, Some(okular), _) => (okular, "--page"),
        (_, _, Some(kate)) => (kate, "--line"),
        _ => {
            let opener = platform::files::program("xdg-open").ok_or_else(|| {
                Fault::new(
                    "unavailable",
                    "no editor is installed (neither Kate nor xdg-open was found)",
                )
            })?;
            let mut open = tokio::process::Command::new(opener);
            open.arg(path);
            let out = match crate::session::process::run(&mut open, &[], 64 * 1024, 15).await {
                Err(e) if e.code == "timeout" => None,
                other => Some(other?),
            };
            if let Some(out) = out.filter(|o| !o.success) {
                let detail = text(&out).chars().take(200).collect::<String>();
                let detail = if detail.is_empty() {
                    String::new()
                } else {
                    format!(" ({detail})")
                };
                return Err(Fault::failed(format!(
                    "no application could open {shown}{detail}"
                )));
            }
            return Ok(format!(
                "Opened {shown}{}",
                if line.is_some() {
                    " (the opener cannot go to a line)."
                } else {
                    "."
                }
            ));
        }
    };
    let mut command = std::process::Command::new(program);
    if let Some(line) = line {
        command.args([flag, &line.to_string()]);
    }
    detach(&mut command)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| Fault::failed(format!("could not open {shown}: {e}")))?;
    Ok(match line {
        Some(line) => format!("Opened {shown} at line {line}."),
        None => format!("Opened {shown}."),
    })
}
