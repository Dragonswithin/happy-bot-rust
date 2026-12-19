//! Happy Bot's own Home Assistant: set it up for a user who has none, and
//! remove it (reference `homeassistant_setup.py`).
//!
//! Nothing here runs until the user presses the setup button. The official
//! image (`IMAGE`, its resolved digest kept in the state) runs under Podman or
//! Docker (`units::container_engine`) as the user unit `UNIT`, with the
//! computer's own network so it can find devices. `configuration.yaml` makes
//! the web page and API listen on 127.0.0.1 from the first start, and
//! `keep_local` confirms that over the websocket API because Home Assistant
//! 2026.11 and later revert an unconfirmed setting after five minutes. Setup
//! refuses to finish otherwise and stops the unit.
//!
//! Files: the configuration and history in `<data>/homeassistant` (the
//! `home` feature location), the state in `homeassistant-state.json`. Under
//! Docker the container writes as root, so deleting the data runs `rm` inside
//! the container. `remove` without `delete_data` keeps the home, its image
//! and its port so setting up again brings it back. Units and state written
//! by Happy Bot KDE use the same names and shapes and are adopted as they
//! are; only a new setup rewrites the unit (with the Rust session as its
//! `PartOf`).
//!
//! `LOCK` serializes setup and removal. Callers run setup as a background
//! job; each step has its own deadline (an image pull up to an hour, the
//! first start up to `START`).
use super::{
    super::{
        api::{Fault, Result},
        network, platform, process, store, units,
    },
    socket,
};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
use tokio::{sync::Mutex, time::Instant};

pub(super) const UNIT: &str = "happy-bot-homeassistant.service";
const CONTAINER: &str = "happy-bot-homeassistant";
const IMAGE: &str = "ghcr.io/home-assistant/home-assistant";
const START: Duration = Duration::from_secs(600);
pub(super) const MIN_PASSWORD: usize = 8;
static LOCK: Mutex<()> = Mutex::const_new(());

pub(super) fn folder() -> PathBuf {
    platform::data_root().join("homeassistant")
}
fn state_file() -> PathBuf {
    platform::locations::feature_file(
        "home",
        &platform::data_root().join("homeassistant-state.json"),
    )
}
pub(super) fn state() -> Value {
    store::json(&state_file(), json!({}))
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}
fn save_state(v: &Value) -> Result<()> {
    store::save(&state_file(), v)
}
pub(super) fn port(current: &Value) -> Option<u64> {
    current["port"].as_u64().filter(|p| *p > 0)
}
pub(super) fn url(current: &Value) -> String {
    format!("http://127.0.0.1:{}", port(current).unwrap_or_default())
}
pub(super) fn configuration_text(port: u64) -> String {
    format!(
        "# Written by Happy Bot (homeassistant_setup.py): Home Assistant's usual setup, on this computer only.\ndefault_config:\n\nhttp:\n  server_host: 127.0.0.1\n  server_port: {port}\n"
    )
}
pub(super) fn unit_text(engine: &str, image: &str, data: &str) -> String {
    let q = units::quote;
    format!(
        "[Unit]\nDescription=Happy Bot home automation (Home Assistant)\nX-HappyBot=yes\nX-HappyBotRust=yes\nPartOf={daemon}\n[Service]\nExecStartPre=-{e} rm -f {CONTAINER}\nExecStart={e} run --rm --name {CONTAINER} --pull=never --network=host -v {v} -v /etc/localtime:/etc/localtime:ro {i}\nExecStop={e} stop -t 30 {CONTAINER}\nRestart=on-failure\nRestartSec=10\n[Install]\nWantedBy={daemon}\n",
        daemon = units::DAEMON,
        e = q(engine),
        v = q(&format!("{data}:/config:Z")),
        i = q(image),
    )
}
async fn run(engine: &str, args: &[&str], seconds: u64, problem: &str) -> Result<String> {
    let mut cmd = tokio::process::Command::new(engine);
    cmd.args(args);
    let out = process::run(&mut cmd, &[], 1024 * 1024, seconds)
        .await
        .map_err(|_| Fault::failed(problem))?;
    if !out.success {
        return Err(Fault::failed(problem));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
/// Pull the `stable` image; the digest it resolved to.
async fn pull(engine: &str) -> Result<String> {
    let tag = format!("{IMAGE}:stable");
    run(
        engine,
        &["pull", &tag],
        3600,
        "Home Assistant could not be downloaded. Check the internet connection and free space (it needs about 2 GB), then try again.",
    )
    .await?;
    let out = run(
        engine,
        &[
            "image",
            "inspect",
            &tag,
            "--format",
            "{{range .RepoDigests}}{{println .}}{{end}}",
        ],
        60,
        "The Home Assistant image could not be checked.",
    )
    .await?;
    out.split_whitespace()
        .find_map(|line| {
            line.split_once("@sha256:")
                .map(|(_, d)| format!("sha256:{d}"))
        })
        .ok_or_else(|| Fault::failed("The Home Assistant image could not be checked."))
}
async fn http(method: &str, address: &str, body: Option<Value>, token: &str, form: bool) -> Result {
    let url = network::endpoint(address)?;
    let client = network::client(&url, Duration::from_secs(30))?;
    let mut request = if method == "POST" {
        client.post(url)
    } else {
        client.get(url)
    };
    request = request.header("User-Agent", "Happy Bot");
    if !token.is_empty() {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = if form {
            let mut encoded = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in body.as_object().into_iter().flatten() {
                encoded.append_pair(k, v.as_str().unwrap_or_default());
            }
            request
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(encoded.finish())
        } else {
            request.json(&body)
        };
    }
    let response = request
        .send()
        .await
        .map_err(|_| Fault::new("unavailable", "Home Assistant did not answer."))?;
    let code = response.status().as_u16();
    let bytes = network::read(response, 4 * 1024 * 1024)
        .await
        .map_err(|e| {
            if code == 404 {
                Fault::missing("not found")
            } else {
                e
            }
        })?;
    if bytes.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&bytes)
        .map_err(|_| Fault::failed("Home Assistant's answer could not be read."))
}
/// The onboarding steps, once Home Assistant answers.
async fn wait_for_onboarding(base: &str, wait: Duration) -> Result<Value> {
    let end = Instant::now() + wait;
    loop {
        match http("GET", &format!("{base}/api/onboarding"), None, "", false).await {
            Ok(steps) if steps.is_array() => return Ok(steps),
            Err(e) if e.code == "not_found" => {
                return Ok(json!(
                    ["user", "core_config", "analytics", "integration"]
                        .map(|s| json!({"step":s,"done":true}))
                ));
            }
            _ => (),
        }
        if Instant::now() > end {
            return Err(Fault::failed(
                "Home Assistant did not start. Try again in a few minutes.",
            ));
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}
async fn sign_in(base: &str, client_id: &str, user: &str, password: &str) -> Result<String> {
    let flow = http("POST", &format!("{base}/auth/login_flow"), Some(json!({"client_id":client_id,"handler":["homeassistant",null],"redirect_uri":format!("{base}/?auth_callback=1")})), "", false).await?;
    let id = flow["flow_id"].as_str().unwrap_or_default();
    let done = http(
        "POST",
        &format!("{base}/auth/login_flow/{id}"),
        Some(json!({"client_id":client_id,"username":user,"password":password})),
        "",
        false,
    )
    .await?;
    if done["type"] != "create_entry" {
        return Err(Fault::invalid(format!(
            "Home Assistant did not accept that password for its owner ({user}); use the password you chose when it was first set up."
        )));
    }
    Ok(done["result"].as_str().unwrap_or_default().to_owned())
}
fn first_setup(e: Fault) -> Fault {
    Fault::failed(format!(
        "Home Assistant's first setup did not finish: {}",
        e.message
    ))
}
/// Create the owner (or sign in to a kept one), finish onboarding, confirm
/// "this computer only" and return a long-lived token for Happy Bot.
pub(super) async fn onboard(
    base: &str,
    user: &str,
    password: &str,
    wait: Duration,
) -> Result<String> {
    let steps = wait_for_onboarding(base, wait).await?;
    let done = |name: &str| {
        steps
            .as_array()
            .into_iter()
            .flatten()
            .any(|s| s["step"] == name && s["done"] == true)
    };
    let client_id = format!("{base}/");
    let code = if done("user") {
        sign_in(base, &client_id, user, password).await?
    } else {
        http("POST", &format!("{base}/api/onboarding/users"), Some(json!({"client_id":client_id,"name":user,"username":user,"password":password,"language":"en"})), "", false)
            .await
            .map_err(first_setup)?["auth_code"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    let tokens = http(
        "POST",
        &format!("{base}/auth/token"),
        Some(json!({"grant_type":"authorization_code","code":code,"client_id":client_id})),
        "",
        true,
    )
    .await
    .map_err(first_setup)?;
    let access = tokens["access_token"]
        .as_str()
        .ok_or_else(|| first_setup(Fault::failed("no access token")))?
        .to_owned();
    for (step, body) in [
        ("core_config", json!({})),
        ("analytics", json!({})),
        (
            "integration",
            json!({"client_id":client_id,"redirect_uri":format!("{base}/?auth_callback=1")}),
        ),
    ] {
        if !done(step) {
            http(
                "POST",
                &format!("{base}/api/onboarding/{step}"),
                Some(body),
                &access,
                false,
            )
            .await
            .map_err(first_setup)?;
        }
    }
    keep_local(base, &access, wait).await.map_err(first_setup)?;
    socket::long_lived_token(base, &access)
        .await
        .map_err(first_setup)
}
fn local(config: &Value, port: u16) -> bool {
    if !config.is_object() || !config["error"].is_null() {
        return false;
    }
    let hosts: Vec<&Value> = match &config["server_host"] {
        Value::Array(v) => v.iter().collect(),
        v @ Value::String(_) => vec![v],
        _ => vec![],
    };
    !hosts.is_empty()
        && hosts.iter().all(|h| *h == "127.0.0.1" || *h == "::1")
        && config["server_port"] == port
}
/// Make "this computer only" Home Assistant's confirmed web server setting.
async fn keep_local(base: &str, access: &str, wait: Duration) -> Result<()> {
    let port = url::Url::parse(base)
        .ok()
        .and_then(|u| u.port())
        .unwrap_or(80);
    let mut restarted = false;
    {
        let mut s = socket::Session::open(base, access).await?;
        let config = s.call("http/config", json!({})).await?;
        if local(&config["stable"], port) {
        } else if config["active_config_type"] == "pending" && local(&config["pending"], port) {
            s.call("http/config/promote", json!({})).await?;
        } else {
            s.call(
                "http/config/configure",
                json!({"config":{"server_host":["127.0.0.1"],"server_port":port}}),
            )
            .await?;
            restarted = true;
        }
    }
    if restarted {
        tokio::time::sleep(Duration::from_secs(5)).await;
        wait_for_onboarding(base, wait).await?;
        socket::Session::open(base, access)
            .await?
            .call("http/config/promote", json!({}))
            .await?;
    }
    let config = socket::Session::open(base, access)
        .await?
        .call("http/config", json!({}))
        .await?;
    if !local(&config["stable"], port) {
        return Err(Fault::failed(
            "Home Assistant would not keep to this computer only, so it was not connected.",
        ));
    }
    let file = folder().join("configuration.yaml");
    if std::fs::read_to_string(&file).is_ok_and(|t| t.contains("server_host")) {
        let _ = std::fs::write(
            &file,
            "# Written by Happy Bot (homeassistant_setup.py): Home Assistant's usual setup.\n# Its web page listens on this computer only (kept in Home Assistant's own storage).\ndefault_config:\n",
        );
    }
    Ok(())
}
/// Install, start and onboard Home Assistant; the `home` settings for it.
pub(super) async fn set_up(password: String, progress: impl Fn(&str)) -> Result {
    if password.chars().count() < MIN_PASSWORD {
        return Err(Fault::invalid(format!(
            "Choose a password of at least {MIN_PASSWORD} characters for Home Assistant."
        )));
    }
    let _guard = LOCK.lock().await;
    let engine = units::container_engine().await.ok_or_else(|| {
        Fault::failed(
            "Setting up Home Assistant needs Podman or Docker; install one, then try again.",
        )
    })?;
    let current = state();
    progress("Downloading Home Assistant (about 2 GB)");
    let version = pull(&engine).await?;
    let port = match port(&current).or(current["kept_port"].as_u64().filter(|p| *p > 0)) {
        Some(p) => p,
        None => u64::from(units::free_port(8123..8200)?),
    };
    let user = current["user"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map_or_else(platform::username, str::to_owned);
    let current = json!({"port":port,"user":user,"version":version,"engine":engine});
    let data = folder();
    store::mkdir(&data).map_err(|_| store::storage())?;
    let config = data.join("configuration.yaml");
    if !config.exists() {
        std::fs::write(&config, configuration_text(port)).map_err(|_| store::storage())?;
    }
    save_state(&current)?;
    progress("Starting Home Assistant (its first start takes a few minutes)");
    start(&engine, &version).await?;
    progress("Creating your Home Assistant account");
    let base = url(&current);
    match onboard(&base, &user, &password, START).await {
        Ok(token) => Ok(json!({"url":base,"token":token})),
        Err(e) => {
            // Never leave it running unconfirmed: it would fall back to every network address.
            units::systemctl(&["stop", UNIT]).await;
            Err(e)
        }
    }
}
async fn start(engine: &str, version: &str) -> Result<()> {
    let data = folder();
    let data = data.to_str().ok_or_else(store::storage)?;
    units::write(
        UNIT,
        &unit_text(engine, &format!("{IMAGE}@{version}"), data),
        "A different service already uses Happy Bot's Home Assistant unit name.",
    )
    .await?;
    units::systemctl(&["enable", UNIT]).await;
    let (ok, message) = units::systemctl(&["restart", UNIT]).await;
    if !ok {
        return Err(Fault::failed(format!(
            "Home Assistant could not be started: {message}"
        )));
    }
    Ok(())
}
/// Pull the newest `stable` image and restart with it; the new digest.
pub(super) async fn update() -> Result<String> {
    let _guard = LOCK.lock().await;
    let mut current = state();
    if port(&current).is_none() {
        return Err(Fault::failed("Happy Bot has not set up Home Assistant."));
    }
    let engine = match current["engine"].as_str().filter(|s| !s.is_empty()) {
        Some(e) => e.to_owned(),
        None => units::container_engine()
            .await
            .ok_or_else(|| Fault::failed("Podman or Docker is needed."))?,
    };
    let version = pull(&engine).await?;
    current["version"] = json!(version);
    save_state(&current)?;
    start(&engine, &version).await?;
    Ok(version)
}
/// `happy-bot homeassistant status`.
pub(super) async fn status() -> Value {
    let current = state();
    let set_up = port(&current).is_some();
    json!({"set_up":set_up,"running":units::active(UNIT).await,
        "address":if set_up { url(&current) } else { String::new() },
        "version":current["version"].as_str().unwrap_or("")})
}
/// Stop Home Assistant and delete its unit; its home only with `delete_data`.
pub(super) async fn remove(delete_data: bool) -> Result<()> {
    let _guard = LOCK.lock().await;
    let current = state();
    units::remove(UNIT).await;
    let engine = match current["engine"].as_str().filter(|s| !s.is_empty()) {
        Some(e) => Some(e.to_owned()),
        None => units::container_engine().await,
    };
    let version = current["version"].as_str().unwrap_or_default().to_owned();
    if delete_data && folder().exists() {
        if let Some(engine) = engine.as_deref().filter(|_| !version.is_empty()) {
            let volume = format!("{}:/config:Z", folder().display());
            let image = format!("{IMAGE}@{version}");
            let _ = run(
                engine,
                &[
                    "run",
                    "--rm",
                    "-v",
                    &volume,
                    "--entrypoint",
                    "sh",
                    &image,
                    "-c",
                    "rm -rf /config/* /config/.[!.]*",
                ],
                300,
                "",
            )
            .await;
        }
        units::remove_data("home", &folder());
    }
    if delete_data && let Some(engine) = engine.as_deref().filter(|_| !version.is_empty()) {
        let pinned = format!("{IMAGE}@{version}");
        let stable = format!("{IMAGE}:stable");
        let _ = run(engine, &["image", "rm", &pinned, &stable], 120, "").await;
    }
    save_state(&if delete_data {
        json!({})
    } else {
        json!({"user":current["user"].as_str().unwrap_or(""),"removed":true,"version":version,"engine":engine.unwrap_or_default(),"kept_port":port(&current).or(current["kept_port"].as_u64())})
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_only_and_unit_shapes() {
        assert!(local(
            &json!({"server_host":["127.0.0.1"],"server_port":8123}),
            8123
        ));
        assert!(local(
            &json!({"server_host":"::1","server_port":8123}),
            8123
        ));
        assert!(!local(
            &json!({"server_host":["0.0.0.0"],"server_port":8123}),
            8123
        ));
        assert!(!local(
            &json!({"server_host":["127.0.0.1"],"server_port":8124}),
            8123
        ));
        assert!(!local(&json!({}), 8123));
        let text = unit_text("/usr/bin/podman", "img@sha256:1", "/d");
        assert!(text.contains("X-HappyBot=yes\n"));
        assert!(text.contains("--pull=never --network=host -v \"/d:/config:Z\""));
        assert!(configuration_text(8125).ends_with("server_port: 8125\n"));
    }
    #[tokio::test]
    async fn onboarding_confirms_local_and_replaces_the_old_token() {
        let fake = super::super::fake::Fake::start(json!({"server_host":["127.0.0.1"]})).await;
        let token = onboard(&fake.url, "me", "a long password", Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(token, "LONG-LIVED");
        let log = fake.log.lock().unwrap().clone();
        for step in [
            "/api/onboarding/users",
            "/auth/token",
            "/api/onboarding/core_config",
            "/api/onboarding/integration",
            "auth/delete_refresh_token",
            "auth/long_lived_access_token",
        ] {
            assert!(log.iter().any(|l| l == step), "{step}: {log:?}");
        }
        assert!(!log.iter().any(|l| l == "http/config/configure"));
    }
    #[tokio::test]
    async fn a_home_that_will_not_stay_local_is_refused() {
        let fake = super::super::fake::Fake::start(json!({"server_host":["0.0.0.0"]})).await;
        let err = onboard(&fake.url, "me", "a long password", Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(
            err.message.contains("first setup did not finish"),
            "{}",
            err.message
        );
    }
}
