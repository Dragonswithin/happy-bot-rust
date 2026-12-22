//! Happy Bot's own SearXNG: set it up, keep it current and remove it.
//!
//! Setup's recommended web search (`builtin:searxng` in `search::setup`)
//! calls `set_up`, and the `web_search` role then runs
//! `happy-bot web-search-serve --searxng <url>`. Nothing here runs until the
//! user chooses it, except `update_loop`, which only acts on an instance
//! recorded in `state.json`. Behavior and files match the reference
//! `searxng_setup.py`, so instances the KDE version created keep working:
//!
//! - `<data>/features/searxng/state.json` holds `method` (`container` or
//!   `python`), `port`, `secret`, `version` (image digest or source commit),
//!   `checked` (seconds since the epoch), `contact` and `engine`.
//! - `config/settings.yml` is rewritten from that state: a private
//!   instance on 127.0.0.1 with the limiter, image proxy and public mode off,
//!   JSON results on, and contact-only engines left out without a contact.
//! - The user unit `happy-bot-searxng.service` (marked `X-HappyBot=yes`)
//!   starts and stops with the Rust session service.
//!
//! Updates run from `update_loop` once a day and act weekly. A new version
//! must pass the health check and a test search or the previous one is put
//! back. `LOCK` serializes setup, update and removal. Downloads, image pulls
//! and the first start can take minutes, so callers must not hold other
//! locks. `install` owns the container pull and the Python source route.
mod install;

use crate::session::{
    Session,
    api::{Fault, Result},
    managed, network, platform, process, store,
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;

pub(in crate::session) const UNIT: &str = "happy-bot-searxng.service";
const CONTAINER: &str = "happy-bot-searxng";
const IMAGE: &str = "docker.io/searxng/searxng";
/// The image checked for the reference release (2026-11-28).
const IMAGE_DIGEST: &str =
    "sha256:cf1291dbfb8f21585ebbaeb2665d5ecd10431c62cbbcf6503301f362a9c3f6db";
const DAEMON_UNIT: &str = "app-io.github.dragonswithin.happybot.rust.service";
const UPDATE_SECONDS: f64 = 7. * 86400.;
const CONTACT_ENGINES: [&str; 3] = ["wikipedia", "wikidata", "openstreetmap"];
const UNUSABLE_ENGINES: [&str; 2] = ["torch", "ahmia"];
const START_SECONDS: u64 = 120;
const TEST_QUERY: &str = "weather";
static LOCK: Mutex<()> = Mutex::const_new(());

fn setup_error(message: impl Into<String>) -> Fault {
    Fault::failed(message)
}
pub(in crate::session) fn folder() -> PathBuf {
    platform::data_root().join("features/searxng")
}
pub(in crate::session) fn state() -> Value {
    store::json(&folder().join("state.json"), json!({}))
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}
fn save_state(value: &Value) -> Result<()> {
    store::mkdir(&folder()).map_err(|_| store::storage())?;
    store::save(&folder().join("state.json"), value)
}
fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0., |d| d.as_secs_f64())
}
fn port_of(current: &Value) -> u64 {
    current["port"].as_u64().unwrap_or_default()
}
pub(in crate::session) fn url(port: u64) -> String {
    format!("http://127.0.0.1:{port}")
}
pub(in crate::session) fn installed() -> bool {
    state()["method"].as_str().is_some_and(|m| !m.is_empty())
}

/// The optional contact as SearXNG wants it: "", `mailto:` or a web page.
pub(in crate::session) fn contact_url(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.chars().count() > 200
        || value
            .chars()
            .any(|c| (c as u32) < 32 || "\"'\\<> ".contains(c))
    {
        return Err(Fault::invalid(
            "Enter the contact as one email address or web page address, or leave it empty.",
        ));
    }
    if value.starts_with("http://") || value.starts_with("https://") {
        return Ok(value.into());
    }
    let address = value.strip_prefix("mailto:").unwrap_or(value);
    let (name, domain) = address.split_once('@').unwrap_or((address, ""));
    if name.is_empty() || !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.')
    {
        return Err(Fault::invalid(
            "Enter the contact as an email address or a web page starting with https://, or leave it empty.",
        ));
    }
    Ok(format!("mailto:{address}"))
}

/// Settings for a private instance on this computer.
fn settings_text(secret: &str, port: u64, container: bool, contact: &str) -> String {
    let (bind, listen) = if container {
        ("0.0.0.0", 8080)
    } else {
        ("127.0.0.1", port)
    };
    let mut removed: Vec<&str> = UNUSABLE_ENGINES.to_vec();
    if contact.is_empty() {
        removed.extend(CONTACT_ENGINES)
    }
    // A JSON string is valid YAML, so the contact cannot change other keys.
    let general = if contact.is_empty() {
        String::new()
    } else {
        format!("general:\n  contact_url: {}\n", json!(contact))
    };
    format!(
        "# Written by Happy Bot for a private SearXNG on this computer. Happy Bot rewrites it.\nuse_default_settings:\n  engines:\n    remove: [{}]\n{general}server:\n  secret_key: \"{secret}\"\n  bind_address: \"{bind}\"\n  port: {listen}\n  limiter: false\n  public_instance: false\n  image_proxy: false\nsearch:\n  formats: [html, json]\n",
        removed.join(", ")
    )
}
fn write_settings(current: &Value) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let config = folder().join("config");
    store::mkdir(&config).map_err(|_| store::storage())?;
    let container = current["method"] == "container";
    // The container's own user must read the settings; the 0700 parent keeps others out.
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o755))
        .map_err(|_| store::storage())?;
    let text = settings_text(
        current["secret"].as_str().unwrap_or_default(),
        port_of(current),
        container,
        current["contact"].as_str().unwrap_or_default(),
    );
    let path = config.join("settings.yml");
    store::replace(&path, text.as_bytes())?;
    let mode = if container { 0o644 } else { 0o600 };
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
        .map_err(|_| store::storage())
}
/// One `ExecStart` argument in double quotes, escaped for systemd.
fn q(raw: &str) -> String {
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    format!("\"{escaped}\"")
}
fn unit_text(current: &Value) -> Result<String> {
    let config = folder().join("config");
    let version = current["version"].as_str().unwrap_or_default();
    let service = if current["method"] == "container" {
        let engine = q(current["engine"].as_str().unwrap_or_default());
        let port = port_of(current);
        let mount = q(&format!("{}:/etc/searxng:ro,Z", config.display()));
        let image = q(&format!("{IMAGE}@{version}"));
        format!(
            "ExecStartPre=-{engine} rm -f {CONTAINER}\nExecStart={engine} run --rm --name {CONTAINER} --pull=never -p 127.0.0.1:{port}:8080 -e FORCE_OWNERSHIP=false -v {mount} {image}\nExecStop={engine} stop -t 10 {CONTAINER}\n"
        )
    } else {
        let source = folder().join(format!("source-{version}"));
        let python = folder().join(format!("env-{version}/bin/python"));
        let env = |name: &str, value: &std::path::Path| {
            q(&format!("{name}={}", value.display())).replace("$$", "$")
        };
        format!(
            "Environment={}\nEnvironment={}\nWorkingDirectory={}\nExecStart={} -m searx.webapp\nUMask=0077\n",
            env("SEARXNG_SETTINGS_PATH", &config.join("settings.yml")),
            env("PYTHONPATH", &source),
            q(&source.to_string_lossy()),
            q(&python.to_string_lossy()),
        )
    };
    Ok(format!(
        "[Unit]\nDescription=Happy Bot web search (SearXNG)\nX-HappyBot=yes\nX-HappyBotRust=yes\nPartOf={DAEMON_UNIT}\n[Service]\n{service}Restart=on-failure\nRestartSec=5\n[Install]\nWantedBy={DAEMON_UNIT}\n"
    ))
}
async fn systemctl(args: &[&str]) -> Result<()> {
    let mut all = vec!["--user"];
    all.extend(args);
    process::text("systemctl", &all).await.map(|_| ())
}
async fn start(current: &Value) -> Result<()> {
    let dir = managed::dir();
    store::mkdir(&dir).map_err(|_| store::storage())?;
    let path = dir.join(UNIT);
    if path.exists() && managed::unit(UNIT).is_none() {
        return Err(setup_error(
            "A different service already uses Happy Bot’s web search unit name.",
        ));
    }
    store::replace(&path, unit_text(current)?.as_bytes())?;
    systemctl(&["daemon-reload"]).await?;
    systemctl(&["restart", UNIT])
        .await
        .map_err(|_| setup_error("SearXNG could not be started. Check its service log."))
}
/// Wait for the instance, then prove it answers a real search with results.
async fn healthy(port: u64) -> Result<()> {
    let base = url(port);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(START_SECONDS);
    loop {
        if let Ok(probe) = network::endpoint(&format!("{base}/healthz"))
            && let Ok(client) = network::client(&probe, Duration::from_secs(5))
            && client
                .get(probe)
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
        {
            break;
        }
        if tokio::time::Instant::now() > deadline {
            return Err(setup_error(
                "SearXNG did not start. Try again, or choose another web search.",
            ));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let search = network::endpoint(&format!("{base}/search?q={TEST_QUERY}&format=json"))?;
    let client = network::client(&search, Duration::from_secs(30))?;
    let reply = client
        .get(search)
        .send()
        .await
        .map_err(network::unreachable)?;
    let body: Value =
        serde_json::from_slice(&network::read(reply, 8 * 1024 * 1024).await?).unwrap_or_default();
    if body["results"].as_array().is_none_or(Vec::is_empty) {
        return Err(setup_error(
            "SearXNG started but found nothing for a test search. Check the internet connection, then try again.",
        ));
    }
    Ok(())
}

/// Install (or repair) and start the instance. Returns its address once a
/// test search worked. `contact` of `None` keeps the saved one.
pub(in crate::session) async fn set_up(s: &Arc<Session>, contact: Option<&str>) -> Result<String> {
    let _lock = LOCK.lock().await;
    let saved = state();
    let contact = match contact {
        Some(raw) => contact_url(raw)?,
        None => saved["contact"].as_str().unwrap_or_default().to_owned(),
    };
    let route = match saved["method"].as_str().filter(|m| !m.is_empty()) {
        Some(m) => m.to_owned(),
        None => install::method().await,
    };
    if route.is_empty() {
        return Err(setup_error(
            "Setting up SearXNG needs Podman or Docker, or the uv installer. Install one from your software manager, or choose another web search.",
        ));
    }
    store::mkdir(&folder()).map_err(|_| store::storage())?;
    let port = match port_of(&saved) {
        0 => std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .map_err(|_| setup_error("Could not reserve a local port."))?
            .port()
            .into(),
        p => p,
    };
    let secret = match saved["secret"].as_str().filter(|v| !v.is_empty()) {
        Some(v) => v.to_owned(),
        None => store::random_id()? + &store::random_id()?,
    };
    let mut current = json!({"method":route,"port":port,"secret":secret,
        "version":saved["version"].as_str().unwrap_or_default(),
        "checked":saved["checked"].as_f64().unwrap_or(0.),"contact":contact});
    if route == "container" {
        let engine = install::container_engine().await;
        if engine.is_empty() {
            return Err(setup_error(
                "Podman or Docker is no longer available. Install one, or remove Happy Bot’s SearXNG and set it up again.",
            ));
        }
        current["engine"] = engine.clone().into();
        if current["version"] == "" {
            current["version"] = IMAGE_DIGEST.into()
        }
        let reference = format!(
            "{IMAGE}@{}",
            current["version"].as_str().unwrap_or_default()
        );
        install::pull(&engine, &reference).await?;
    } else {
        if current["version"] == "" {
            current["version"] = install::SOURCE_COMMIT.into()
        }
        let version = current["version"].as_str().unwrap_or_default().to_owned();
        install::source(s, &version).await?;
    }
    if current["checked"].as_f64() == Some(0.) {
        current["checked"] = now().into()
    }
    write_settings(&current)?;
    save_state(&current)?;
    start(&current).await?;
    let _ = systemctl(&["enable", UNIT]).await;
    healthy(port).await?;
    Ok(url(port))
}

/// Move to the newest version when a week has passed or `force` is set.
/// Returns what happened in words, like the reference CLI prints.
pub(in crate::session) async fn update(s: &Arc<Session>, force: bool) -> String {
    let _lock = LOCK.lock().await;
    let mut current = state();
    let Some(route) = current["method"]
        .as_str()
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
    else {
        return "Happy Bot's SearXNG is not set up.".into();
    };
    if !force && now() - current["checked"].as_f64().unwrap_or(0.) < UPDATE_SECONDS {
        return "SearXNG was checked for updates recently.".into();
    }
    let previous = current.clone();
    let old = previous["version"].as_str().unwrap_or_default().to_owned();
    let newest = if route == "container" {
        install::pull(
            current["engine"].as_str().unwrap_or_default(),
            &format!("{IMAGE}:latest"),
        )
        .await
    } else {
        match install::latest_commit().await {
            Ok(commit) if commit != old => install::source(s, &commit).await.map(|()| commit),
            other => other,
        }
    };
    let newest = match newest {
        Ok(v) => v,
        Err(e) => return format!("SearXNG could not be checked for updates: {}", e.message),
    };
    current["checked"] = now().into();
    if newest == old {
        let _ = save_state(&current);
        return "SearXNG is up to date.".into();
    }
    current["version"] = newest.clone().into();
    let tried = async {
        start(&current).await?;
        healthy(port_of(&current)).await
    }
    .await;
    if let Err(e) = tried {
        let mut kept = previous.clone();
        kept["checked"] = current["checked"].clone();
        let _ = save_state(&kept);
        let _ = start(&kept).await;
        install::forget(&kept, &newest).await;
        return format!(
            "The newest SearXNG did not pass its test search, so the previous one is kept: {}",
            e.message
        );
    }
    let _ = save_state(&current);
    install::forget(&current, &old).await;
    "SearXNG was updated.".into()
}

/// Check daily whether the weekly update is due, for the daemon's lifetime.
pub(in crate::session) async fn update_loop(s: Arc<Session>) {
    loop {
        let wait = if installed() { 86400 } else { 3600 };
        tokio::time::sleep(Duration::from_secs(wait)).await;
        if installed() {
            let report = update(&s, false).await;
            eprintln!("{report}");
        }
    }
}

/// Stop and delete the instance: its unit, image or environment and files.
pub(in crate::session) async fn remove() -> Result<()> {
    let _lock = LOCK.lock().await;
    let current = state();
    if managed::unit(UNIT).is_some() {
        let _ = systemctl(&["disable", "--now", UNIT]).await;
        let _ = std::fs::remove_file(managed::dir().join(UNIT));
        let _ = systemctl(&["daemon-reload"]).await;
    }
    install::discard(&current).await;
    let dir = folder();
    let backing = dir.canonicalize().unwrap_or_else(|_| dir.clone());
    let _ = std::fs::remove_dir_all(&backing);
    if dir.is_symlink() {
        // Keep a relocated feature store's location; only its contents go.
        store::mkdir(&backing).map_err(|_| store::storage())?;
    }
    Ok(())
}

/// What setting up would download, for the setup choice's description.
pub(in crate::session) async fn describe_download() -> &'static str {
    match install::method().await.as_str() {
        "container" => {
            "Happy Bot downloads SearXNG's official container (about 280 MB) and runs it on this computer only."
        }
        "python" => {
            "Happy Bot downloads SearXNG and its parts (up to about 100 MB) and runs it on this computer only."
        }
        _ => "",
    }
}

/// `POST /searxng` for `happy-bot searxng status|update|remove`. An update
/// from the command line is forced, like the reference.
pub(in crate::session) async fn route(s: &Arc<Session>, action: &str) -> Result {
    match action {
        "status" => {
            let mut out = status();
            out["ok"] = true.into();
            Ok(out)
        }
        "update" => Ok(json!({"ok":true,"message":update(s, true).await})),
        "remove" => remove()
            .await
            .map(|()| json!({"ok":true,"message":"Happy Bot's SearXNG was removed."})),
        _ => Err(Fault::invalid("Choose status, update or remove.")),
    }
}
/// `happy-bot searxng status`, as the reference prints it.
pub(in crate::session) fn status() -> Value {
    let current = state();
    let mut out = json!({});
    for key in ["method", "port", "version", "checked"] {
        out[key] = current.get(key).cloned().unwrap_or(Value::Null);
    }
    out["set_up"] = installed().into();
    out["address"] = if current.as_object().is_some_and(|m| !m.is_empty()) {
        url(port_of(&current)).into()
    } else {
        "".into()
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contacts_and_settings_match_the_reference() {
        assert_eq!(contact_url("").unwrap(), "");
        assert_eq!(
            contact_url(" me@example.org ").unwrap(),
            "mailto:me@example.org"
        );
        assert_eq!(contact_url("https://x.org/c").unwrap(), "https://x.org/c");
        for bad in ["me@", "a b@c.d", "me@.org", "x\"@y.z"] {
            assert!(contact_url(bad).is_err(), "{bad}")
        }
        let text = settings_text("k", 4000, true, "");
        assert!(text.contains("remove: [torch, ahmia, wikipedia, wikidata, openstreetmap]"));
        assert!(text.contains("bind_address: \"0.0.0.0\"\n  port: 8080\n"));
        assert!(!text.contains("general:"));
        let text = settings_text("k", 4000, false, "mailto:me@example.org");
        assert!(text.contains("general:\n  contact_url: \"mailto:me@example.org\"\n"));
        assert!(text.contains("remove: [torch, ahmia]"));
        assert!(text.contains("bind_address: \"127.0.0.1\"\n  port: 4000\n"));
    }
    #[test]
    fn container_unit_matches_the_reference_layout() {
        let current = json!({"method":"container","engine":"/usr/bin/docker","port":49341,"version":"sha256:ab"});
        let unit = unit_text(&current).unwrap();
        assert!(unit.contains("ExecStartPre=-\"/usr/bin/docker\" rm -f happy-bot-searxng\n"));
        assert!(unit.contains("run --rm --name happy-bot-searxng --pull=never -p 127.0.0.1:49341:8080 -e FORCE_OWNERSHIP=false -v \""));
        assert!(unit.contains(":/etc/searxng:ro,Z\" \"docker.io/searxng/searxng@sha256:ab\"\n"));
        assert!(unit.contains(
            "X-HappyBot=yes\nX-HappyBotRust=yes\nPartOf=app-io.github.dragonswithin.happybot.rust.service\n"
        ));
        // The existing adoption check still recognizes the unit.
        let exec = managed::setting(&unit, "ExecStart").unwrap();
        assert!(exec.contains(" -p 127.0.0.1:49341:8080 ") && exec.contains("--pull=never"));
    }
}
