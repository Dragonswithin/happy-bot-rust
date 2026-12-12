//! One-shot command-line interface for desktop health.
//!
//! On Linux, status resolves the private runtime directory through the platform crate,
//! reads daemon.json and the bearer token, and prints the authenticated JSON response.
//! An invalid endpoint, malformed state or failed request produces a failing exit status.
//! The client restricts the destination to IPv4 loopback and disables proxies and redirects
//! so credentials stay with the discovered session. It owns no persistent state.
#[cfg(target_os = "linux")]
fn status() -> Result<(), Box<dyn std::error::Error>> {
    use happy_bot_platform as platform;
    use std::{
        env, fs,
        net::{Ipv4Addr, SocketAddrV4},
        time::Duration,
    };
    if env::args().skip(1).collect::<Vec<_>>() != ["status"] {
        return Err("usage: happy-bot status".into());
    }
    let root = platform::runtime_root();
    let state: serde_json::Value = serde_json::from_slice(&fs::read(root.join("daemon.json"))?)?;
    let addr: SocketAddrV4 = state["base_url"]
        .as_str()
        .and_then(|s| s.strip_prefix("http://"))
        .ok_or("invalid daemon URL")?
        .parse()?;
    if *addr.ip() != Ipv4Addr::LOCALHOST {
        return Err("invalid daemon address".into());
    }
    let token = fs::read_to_string(root.join("token"))?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let data = agent
        .get(format!("http://{addr}/health"))
        .header("Authorization", format!("Bearer {}", token.trim()))
        .call()?
        .body_mut()
        .read_to_string()?;
    let health: serde_json::Value = serde_json::from_str(&data)?;
    println!("{}", serde_json::to_string_pretty(&health)?);
    if health["status"] == "recovery" {
        return Err("fix config.json and restart the session daemon".into());
    }
    Ok(())
}
#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    match status() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("happy-bot: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Desktop session discovery is pending for this platform.");
    std::process::exit(1)
}
