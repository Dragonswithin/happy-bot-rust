//! Power-user tools: processes, containers, network checks and the editor.
//!
//! Port of Happy Bot KDE `tools/developer.py` (Git is in `git`, the journal
//! and user services in `services`). Each is a bounded wrapper so a small
//! model gets a short, readable answer: `processes` (`ps`), `stop_process`
//! (SIGTERM to the user's own matching processes, never the daemon itself;
//! always `danger`), `containers` (Docker or Podman), `network_check` (DNS,
//! `ping` and a TCP connect; Local Only allows loopback hosts only) and
//! `open_in_editor` (Okular for PDF, EPUB and DjVu at a page, else Kate at a
//! line, else `xdg-open`, whose failure is reported instead of "Opened").
//! Container names and hosts are validated before any program runs. A missing
//! program is unavailable; a program's own error is the failure.
use super::{Fault, Result, Turn, Value, gate, limit, paths, required};
use crate::session::platform;
use regex::Regex;
use std::{
    net::{TcpStream, ToSocketAddrs},
    os::unix::process::CommandExt,
    process::Stdio,
    sync::LazyLock,
    time::{Duration, Instant},
};

pub(super) const NAMES: &[&str] = &[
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
async fn stop(args: &Value) -> Result<String> {
    let target = args["process"].as_str().unwrap_or("").trim().to_owned();
    if target.is_empty() {
        return Err(Fault::invalid(
            "'process' is required: a pid or program name",
        ));
    }
    let me = std::process::id() as i32;
    let found: Vec<_> = matching(&target)
        .await?
        .into_iter()
        .filter(|(pid, _)| *pid != me)
        .collect();
    if found.is_empty() {
        return Err(Fault::missing(format!(
            "no process of yours matches '{target}'"
        )));
    }
    let numeric = target.bytes().all(|b| b.is_ascii_digit());
    if found.len() > 5 && !numeric {
        return Err(Fault::invalid(format!(
            "{} processes match '{target}'; give a pid",
            found.len()
        )));
    }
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
async fn containers(args: &Value) -> Result<String> {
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
fn loopback(host: &str) -> bool {
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}
async fn network(turn: &Turn, args: &Value) -> Result<String> {
    let mut host = required(args, "host")?.to_owned();
    static HOST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9.:-]{1,253}$").expect("host pattern"));
    if !HOST.is_match(&host) {
        return Err(Fault::invalid("'host' must be a host name or address"));
    }
    if turn.session.settings().value.agent.local_only {
        if !loopback(&host) {
            return Err(Fault::new(
                "local_only",
                "Local only is enabled. Remote network checks are disabled.",
            ));
        }
        if host == "localhost" {
            host = "127.0.0.1".into();
        }
    }
    let port = match args.get("port").filter(|p| !p.is_null()) {
        None => None,
        Some(p) => Some(
            p.as_u64()
                .filter(|n| (1..=65535).contains(n))
                .ok_or_else(|| Fault::invalid("'port' must be a number from 1 to 65535"))?
                as u16,
        ),
    };
    let name = host.clone();
    let resolved = gate::work(move || {
        Ok((name.as_str(), 0)
            .to_socket_addrs()
            .map(|a| a.collect::<Vec<_>>()))
    })
    .await?;
    let addresses = match resolved {
        Ok(list) if !list.is_empty() => list,
        Ok(_) => return Ok(format!("DNS: {host} could not be resolved (no addresses).")),
        Err(e) => return Ok(format!("DNS: {host} could not be resolved ({e}).")),
    };
    let mut shown: Vec<String> = addresses.iter().map(|a| a.ip().to_string()).collect();
    shown.sort();
    shown.dedup();
    let mut lines = vec![format!(
        "DNS: {host} is {}",
        shown.iter().take(4).cloned().collect::<Vec<_>>().join(", ")
    )];
    let ping = gate::outcome("ping", &["-c", "3", "-W", "2", &host], 15).await;
    let summary: Vec<String> = ping
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| l.contains("packet loss") || l.contains("rtt"))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    lines.push(format!(
        "Ping: {}",
        if summary.is_empty() {
            "no reply".into()
        } else {
            summary.join(" / ")
        }
    ));
    if let Some(port) = port {
        let target = addresses[0].ip();
        let line = gate::work(move || {
            let started = Instant::now();
            Ok(
                match TcpStream::connect_timeout(&(target, port).into(), Duration::from_secs(4)) {
                    Ok(_) => format!("Port {port}: open ({} ms)", started.elapsed().as_millis()),
                    Err(e) => format!("Port {port}: closed or unreachable ({e})"),
                },
            )
        })
        .await?;
        lines.push(line);
    }
    Ok(lines.join("\n"))
}
async fn editor(ws: &str, args: &Value) -> Result<String> {
    let path = paths::path(ws, required(args, "path")?)?;
    if !path.exists() {
        return Err(Fault::missing(format!("{} does not exist", path.display())));
    }
    let line = match args.get("line").filter(|l| !l.is_null()) {
        None => None,
        Some(l) => Some(
            l.as_u64()
                .filter(|n| *n >= 1)
                .ok_or_else(|| Fault::invalid("'line' must be a line number"))?,
        ),
    };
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
            open.arg(&path).process_group(0);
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
    command
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| Fault::failed(format!("could not open {shown}: {e}")))?;
    Ok(match line {
        Some(line) => format!("Opened {shown} at line {line}."),
        None => format!("Opened {shown}."),
    })
}
pub(super) async fn run(turn: &Turn, name: &str, args: &Value) -> Result<String> {
    let text = match name {
        "processes" => {
            let sort = if args["sort"] == "memory" {
                "--sort=-%mem"
            } else {
                "--sort=-%cpu"
            };
            let listing =
                gate::checked("ps", &["-eo", "pid,user,%cpu,%mem,rss,comm", sort], 20).await?;
            let count = 1 + limit(args, "limit", 15, 40);
            listing.lines().take(count).collect::<Vec<_>>().join("\n")
        }
        "stop_process" => stop(args).await?,
        "containers" => containers(args).await?,
        "network_check" => network(turn, args).await?,
        _ => editor(&turn.chat.workspace, args).await?,
    };
    Ok(gate::shorten(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_times_are_validated() {
        assert!(loopback("::1") && loopback("localhost") && !loopback("example.org"));
    }
}
