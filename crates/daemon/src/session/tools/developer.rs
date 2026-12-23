//! Power-user tools: processes, containers, network checks and the editor.
//!
//! Port of Happy Bot KDE `tools/developer.py` (Git is in `git`, the journal
//! and user services in `services`). Each gives a short, readable answer to a
//! small model: `processes`, `stop_process` (the user's own matching programs,
//! never the daemon itself; always `danger`), `containers`, `network_check` (DNS,
//! ping and a TCP connect; Local Only allows loopback hosts only) and
//! `open_in_editor`. This file holds the rules, which are the same everywhere,
//! and checks every argument first. `system` does the work: `linux` with the
//! programs of Linux, `windows` with Windows itself, which has no `containers`.
use super::{Fault, Result, Turn, Value, gate, limit, paths, required};
use regex::Regex;
use std::{
    net::{TcpStream, ToSocketAddrs},
    sync::LazyLock,
    time::{Duration, Instant},
};

#[cfg(target_os = "linux")]
#[path = "developer/linux.rs"]
mod system;
#[cfg(windows)]
#[path = "developer/windows.rs"]
mod system;
pub(super) use system::NAMES;

async fn stop(args: &Value) -> Result<String> {
    let target = args["process"].as_str().unwrap_or("").trim();
    if target.is_empty() {
        return Err(Fault::invalid(
            "'process' is required: a pid or program name",
        ));
    }
    system::stop(target).await
}
/// Whether `count` programs that match `target` are what was meant.
fn few(target: &str, count: usize) -> Result<()> {
    if count == 0 {
        return Err(Fault::missing(format!(
            "no process of yours matches '{target}'"
        )));
    }
    if count > 5 && !target.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Fault::invalid(format!(
            "{count} processes match '{target}'; give a pid"
        )));
    }
    Ok(())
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
    let ping = system::ping(&host, addresses[0].ip()).await;
    lines.push(format!(
        "Ping: {}",
        ping.unwrap_or_else(|| "no reply".into())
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
    system::edit(&path, line).await
}
pub(super) async fn run(turn: &Turn, name: &str, args: &Value) -> Result<String> {
    let text = match name {
        "processes" => {
            system::processes(args["sort"] == "memory", limit(args, "limit", 15, 40)).await?
        }
        "stop_process" => stop(args).await?,
        #[cfg(target_os = "linux")]
        "containers" => system::containers(args).await?,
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
        assert!(few("mail", 5).is_ok() && few("mail", 6).is_err() && few("mail", 0).is_err());
        assert!(loopback("::1") && loopback("localhost") && !loopback("example.org"));
    }
}
