//! Recognize an existing Happy Bot helper by its ownership, service marker,
//! program and configured loopback address. Merely reading status, settings,
//! or typing a file name never starts a provider.
//!
//! `ensure` starts a recognized helper on demand and waits for it to answer:
//! the local chat engine (`/api/version`), the SearXNG container (`/healthz`)
//! and the picture generator, whose unit `pictures::unit::server` recognizes in
//! both the reference's and the Rust daemon's format. The generator answers
//! `/v1/models` only with the bearer key from the unit's `--api-key-file`.
use super::{
    api::{Fault, Result},
    network, platform, process, store,
};
use std::{fs, os::unix::fs::MetadataExt, path::PathBuf, time::Duration};
use tokio::{
    sync::Mutex,
    time::{Instant, sleep},
};

pub(super) const CHAT: &str = "happy-bot-local-chat.service";
pub(super) const WEB: &str = "happy-bot-searxng.service";
pub(super) const PICTURES: &str = "happy-bot-pictures.service";
pub(super) static CHAT_LOCK: Mutex<()> = Mutex::const_new(());
static WEB_LOCK: Mutex<()> = Mutex::const_new(());
pub(super) static PICTURE_LOCK: Mutex<()> = Mutex::const_new(());

pub(super) fn quoted(path: &std::path::Path, exec: bool) -> Result<String> {
    let mut encoded = path
        .to_str()
        .filter(|raw| path.is_absolute() && !raw.chars().any(char::is_control))
        .ok_or_else(|| Fault::invalid("Choose an absolute path without control characters."))?
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    if exec {
        encoded = encoded.replace('$', "$$")
    }
    Ok(encoded)
}
pub(super) fn dir() -> PathBuf {
    platform::config_root().join("systemd/user")
}
pub(super) fn setting<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().rev().find_map(|line| {
        line.strip_prefix(key)?
            .strip_prefix('=')
            .map(|v| v.trim_matches('"'))
    })
}
/// A unit setting's raw value, quotes kept, for `ExecStart=` parsing.
pub(super) fn setting_raw<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .rev()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
}
pub(super) fn variable<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .rev()
        .filter_map(|line| line.strip_prefix("Environment="))
        .find_map(|v| v.trim_matches('"').strip_prefix(key)?.strip_prefix('='))
}
pub(super) fn unit(name: &str) -> Option<String> {
    if !matches!(name, CHAT | WEB | PICTURES) {
        return None;
    }
    let path = dir().join(name);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || meta.uid() != platform::uid() || meta.mode() & 0o022 != 0 {
        return None;
    }
    let text = String::from_utf8(store::bytes(&path, 65536).ok()??).ok()?;
    (setting(&text, "X-HappyBot") == Some("yes")).then_some(text)
}
pub(super) fn address(text: &str) -> Option<String> {
    let port = variable(text, "OLLAMA_HOST")?
        .strip_prefix("127.0.0.1:")?
        .parse::<u16>()
        .ok()?;
    let command = setting(text, "ExecStart")?
        .strip_suffix(" serve")?
        .trim_matches(['"', '\'']);
    (port >= 1024
        && command.starts_with('/')
        && command.ends_with("/bin/ollama")
        && variable(text, "OLLAMA_NO_CLOUD") == Some("1"))
    .then(|| format!("http://127.0.0.1:{port}"))
}
pub(super) fn chat() -> Option<(String, String)> {
    let text = unit(CHAT)?;
    Some((address(&text)?, text))
}
pub(super) async fn control(action: &str, name: &str) -> Result<()> {
    if unit(name).is_none() {
        return Err(Fault::denied("This service is not managed by Happy Bot."));
    }
    let path = process::text(
        "systemctl",
        &["--user", "show", "--value", "--property=FragmentPath", name],
    )
    .await?;
    if std::path::Path::new(&path) != dir().join(name) {
        return Err(Fault::denied(
            "A different service is using the same name. Check the user service settings.",
        ));
    }
    process::text("systemctl", &["--user", action, name]).await?;
    Ok(())
}
/// The picture generator's bearer key, read from the file its unit names.
pub(super) fn picture_key(path: Option<&std::path::Path>) -> Option<String> {
    let bytes = store::bytes(path?, 4096).ok()??;
    let key = String::from_utf8(bytes).ok()?.trim().to_owned();
    (!key.is_empty()).then_some(key)
}
pub(super) async fn ready(addr: &str, probe: &str, key: Option<&str>) -> bool {
    let Ok(url) = network::endpoint(&format!("{addr}{probe}")) else {
        return false;
    };
    let Ok(client) = network::client(&url, Duration::from_secs(2)) else {
        return false;
    };
    let mut request = client.get(url);
    if let Some(key) = key {
        request = request.bearer_auth(key);
    }
    let Ok(response) = request.send().await else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    if !matches!(probe, "/api/version" | "/v1/models") {
        return true;
    }
    network::read(response, 1024 * 1024)
        .await
        .ok()
        .and_then(|v| serde_json::from_slice::<serde_json::Value>(&v).ok())
        .is_some_and(|v| {
            if probe == "/v1/models" {
                v["data"].as_array().is_some_and(|d| !d.is_empty())
            } else {
                v["version"].is_string()
            }
        })
}
pub(super) async fn wait(addr: &str, probe: &str) -> Result<()> {
    wait_with(addr, probe, None, Duration::from_secs(30)).await
}
pub(super) async fn wait_with(
    addr: &str,
    probe: &str,
    key: Option<&str>,
    limit: Duration,
) -> Result<()> {
    let end = Instant::now() + limit;
    loop {
        if ready(addr, probe, key).await {
            return Ok(());
        }
        if Instant::now() >= end {
            return Err(Fault::new(
                "unavailable",
                "The local service did not start in time. Check its settings.",
            ));
        }
        sleep(Duration::from_millis(200)).await;
    }
}
pub(super) async fn ensure(service: &str, url: &str) -> Result<()> {
    if !url.starts_with("http://127.0.0.1:") {
        return Ok(());
    }
    let Some(text) = unit(service) else {
        return Ok(());
    };
    let Ok(endpoint) = network::endpoint(url) else {
        return Ok(());
    };
    let origin = endpoint.origin().ascii_serialization();
    let port = endpoint.port().unwrap_or_default();
    let command = setting(&text, "ExecStart").unwrap_or_default();
    let mut key = None;
    let (lock, probe) = match service {
        CHAT if address(&text).as_deref() == Some(&origin) => (&CHAT_LOCK, "/api/version"),
        WEB if port >= 1024
            && command.contains(&format!(" -p 127.0.0.1:{port}:8080 "))
            && command.contains("--pull=never") =>
        {
            (&WEB_LOCK, "/healthz")
        }
        PICTURES => match super::pictures::unit::server(&text) {
            Some(server) if server.port == port => {
                key = picture_key(server.key_file.as_deref());
                (&PICTURE_LOCK, "/v1/models")
            }
            _ => return Ok(()),
        },
        _ => return Ok(()),
    };
    let _guard = lock.lock().await;
    if ready(&origin, probe, key.as_deref()).await {
        return Ok(());
    }
    control("start", service).await?;
    // A picture model may take a while to load on a slow disk.
    let limit = Duration::from_secs(if service == PICTURES { 60 } else { 30 });
    wait_with(&origin, probe, key.as_deref(), limit).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_managed_local_chat_endpoints_match() {
        let text = "[Unit]\nX-HappyBot=yes\n[Service]\nEnvironment=OLLAMA_HOST=127.0.0.1:20234\nEnvironment=OLLAMA_NO_CLOUD=1\nExecStart=\"/srv/Happy Bot/bin/ollama\" serve\n";
        assert_eq!(address(text).unwrap(), "http://127.0.0.1:20234");
        for invalid in [
            text.replace("127.0.0.1", "0.0.0.0"),
            text.replace("20234", "0"),
            text.replace("ollama", "server"),
            text.replace("CLOUD=1", "CLOUD=0"),
        ] {
            assert_eq!(address(&invalid), None)
        }
    }
}
