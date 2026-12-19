//! Happy Bot's own Immich: set it up for a user who has none, keep it
//! current on request, and remove it (reference `immich_setup.py`).
//!
//! Nothing runs until the user chooses "Set up Immich for me". Immich is four
//! containers run with Podman or Docker Compose (`compose_command`) from
//! Immich's official compose file for `RELEASE`, changed only where Happy
//! Bot needs: its own project and container names, published on 127.0.0.1
//! only, the user's picture folders mounted read-only at their own paths as
//! an external library, and restarts left to the user unit `UNIT`.
//!
//! Files live in `<data>/immich` (the `photo_service` feature location; the
//! folder is kept in the state so a later storage change does not move a
//! running database): `compose.yaml`, `.env` (0600, a random database
//! password), `library`, `postgres` and `backups`. The state is
//! `immich-state.json`, in the reference's shape, so an Immich set up by
//! Happy Bot KDE is recognized, reported and removed unchanged.
//!
//! `set_up` checks memory and space, writes the files, pulls the images,
//! starts the unit, waits for Immich, creates the admin account, an API key
//! with only `immich::REQUIRED_PERMISSIONS`, and the external library, and
//! returns the `photos` settings. A failure stops and deletes what it made.
//! `remove` keeps the photos' folders always and Immich's own data unless
//! asked. Updates on request are owned by `update`. The compose template is
//! `compose.yaml.in`, copied from the reference with Python's doubled braces
//! undone.
//!
//! `LOCK` serializes these; callers run setup as a background job.
use super::{
    super::{
        api::{Fault, Result},
        network, platform, process, store, units,
    },
    immich,
};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
use tokio::{process::Command, sync::Mutex, time::Instant};

pub(super) const RELEASE: &str = "v3.4.2";
const PROJECT: &str = "happy-bot-immich";
pub(super) const UNIT: &str = "happy-bot-immich.service";
pub(super) const START: Duration = Duration::from_secs(600);
pub(super) const PULL_SECONDS: u64 = 3600;
const MIN_MEMORY: u64 = 4 * 1024 * 1024 * 1024;
const MIN_FREE: u64 = 10 * 1024 * 1024 * 1024;
pub(super) static LOCK: Mutex<()> = Mutex::const_new(());

const COMPOSE_TEMPLATE: &str = include_str!("compose.yaml.in");

pub(super) fn state_file() -> PathBuf {
    platform::locations::feature_file(
        "photo_service",
        &platform::data_root().join("immich-state.json"),
    )
}
pub(super) fn state() -> Value {
    store::json(&state_file(), json!({}))
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}
pub(super) fn save_state(v: &Value) -> Result<()> {
    store::save(&state_file(), v)
}
pub(super) fn url(current: &Value) -> String {
    format!(
        "http://127.0.0.1:{}",
        current["port"].as_u64().unwrap_or_default()
    )
}
/// How to run Compose here, or empty when neither engine is usable.
async fn compose_command() -> Vec<String> {
    for candidate in [
        &["podman", "compose"][..],
        &["podman-compose"],
        &["docker", "compose"],
        &["docker-compose"],
    ] {
        let Some(program) = platform::files::program(candidate[0]) else {
            continue;
        };
        let program = program.to_string_lossy().into_owned();
        let mut probe = Command::new(&program);
        probe.args(&candidate[1..]).arg("version");
        if !process::run(&mut probe, &[], 65536, 20)
            .await
            .is_ok_and(|o| o.success)
        {
            continue;
        }
        if candidate[0].starts_with("docker") {
            let Some(docker) = platform::files::program("docker") else {
                continue;
            };
            let mut info = Command::new(docker);
            info.arg("info");
            if !process::run(&mut info, &[], 1024 * 1024, 20)
                .await
                .is_ok_and(|o| o.success)
            {
                continue; // installed, but this user may not use it
            }
        }
        let mut command = vec![program];
        command.extend(candidate[1..].iter().map(|s| (*s).to_owned()));
        return command;
    }
    vec![]
}
fn memory() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("MemTotal:"))
                .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
        })
        .map_or(0, |kb| kb * 1024)
}
fn free(mut folder: PathBuf) -> u64 {
    while !folder.exists() && folder.pop() {}
    nix::sys::statvfs::statvfs(&folder)
        .map(|s| s.blocks_available() * s.fragment_size())
        .unwrap_or(0)
}
/// Whether this computer can run Immich: `{"ok","compose","problem"}`.
pub(super) async fn readiness() -> Value {
    if compose_command().await.is_empty() {
        return json!({"ok":false,"compose":false,"problem":"Immich runs in containers: install Podman with podman-compose (or Docker with Compose) in your software manager, then try again."});
    }
    if memory() < MIN_MEMORY {
        return json!({"ok":false,"compose":true,"problem":"Immich needs at least 4 GB of memory."});
    }
    if free(platform::data_root()) < MIN_FREE {
        return json!({"ok":false,"compose":true,"problem":"Free at least 10 GB of space for Immich, then try again."});
    }
    json!({"ok":true,"compose":true,"problem":""})
}
pub(super) fn compose_text(port: u16, pictures: &[String]) -> String {
    let mounts: String = pictures
        .iter()
        .map(|p| format!("      - {}\n", json!(format!("{p}:{p}:ro"))))
        .collect();
    COMPOSE_TEMPLATE
        .replace("{release}", RELEASE)
        .replace("{project}", PROJECT)
        .replace("{port}", &port.to_string())
        .replace("{pictures}", &mounts)
}
fn env_text(folder: &std::path::Path, password: &str, version: &str) -> String {
    format!(
        "UPLOAD_LOCATION={}\nDB_DATA_LOCATION={}\nIMMICH_VERSION={version}\nDB_PASSWORD={password}\nDB_USERNAME=postgres\nDB_DATABASE_NAME=immich\n",
        folder.join("library").display(),
        folder.join("postgres").display()
    )
}
fn compose_of(current: &Value) -> Vec<String> {
    current["compose"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}
pub(super) async fn compose(
    current: &Value,
    args: &[&str],
    seconds: u64,
    problem: &str,
) -> Result<String> {
    let folder = PathBuf::from(current["folder"].as_str().unwrap_or_default());
    let parts = compose_of(current);
    let (program, rest) = parts
        .split_first()
        .ok_or_else(|| Fault::failed("Immich's containers did not respond."))?;
    let mut cmd = Command::new(program);
    cmd.args(rest)
        .arg("-f")
        .arg(folder.join("compose.yaml"))
        .arg("--env-file")
        .arg(folder.join(".env"))
        .args(args)
        .current_dir(&folder);
    let step = args.first().copied().unwrap_or_default();
    let fallback = if problem.is_empty() {
        format!("Immich's containers failed ({step}).")
    } else {
        problem.to_owned()
    };
    let out = process::run(&mut cmd, &[], 512 * 1024 * 1024, seconds)
        .await
        .map_err(|_| Fault::failed(fallback.clone()))?;
    if !out.success {
        let text = if out.stderr.is_empty() {
            &out.stdout
        } else {
            &out.stderr
        };
        let last = String::from_utf8_lossy(text)
            .trim()
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned();
        return Err(Fault::failed(
            format!("{fallback} {last}").trim_end().to_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
fn unit_text(current: &Value) -> String {
    let q = units::quote;
    let folder = PathBuf::from(current["folder"].as_str().unwrap_or_default());
    let compose = compose_of(current)
        .iter()
        .map(|p| q(p))
        .collect::<Vec<_>>()
        .join(" ");
    let files = format!(
        "-f {} --env-file {}",
        q(&folder.join("compose.yaml").to_string_lossy()),
        q(&folder.join(".env").to_string_lossy())
    );
    format!(
        "[Unit]\nDescription=Happy Bot photo search (Immich)\nX-HappyBot=yes\nX-HappyBotRust=yes\n[Service]\nWorkingDirectory={}\nExecStart={compose} {files} up --remove-orphans\nExecStop={compose} {files} down\nRestart=on-failure\nRestartSec=15\nTimeoutStopSec=120\n[Install]\nWantedBy=default.target\n",
        q(&folder.to_string_lossy())
    )
}
pub(super) async fn wait(address: &str, limit: Duration) -> Result<()> {
    let end = Instant::now() + limit;
    loop {
        if let Ok(url) = network::endpoint(&format!("{address}/api/server/ping"))
            && let Ok(client) = network::client(&url, Duration::from_secs(5))
            && let Ok(resp) = client.get(url).send().await
            && let Ok(bytes) = network::read(resp, 4096).await
            && serde_json::from_slice::<Value>(&bytes).is_ok_and(|v| v["res"] == "pong")
        {
            return Ok(());
        }
        if Instant::now() > end {
            return Err(Fault::failed(
                "Immich did not start in time. Try again; its first start can take several minutes.",
            ));
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}
async fn call(address: &str, method: &str, path: &str, body: Option<Value>, token: &str) -> Result {
    let refused =
        |detail: String| Fault::failed(format!("Immich refused a setup step ({path}): {detail}"));
    let url = network::endpoint(&format!("{address}/api{path}"))?;
    let client = network::client(&url, Duration::from_secs(60))?;
    let mut req = if method == "POST" {
        client.post(url)
    } else {
        client.get(url)
    };
    req = req.header("Accept", "application/json");
    if !token.is_empty() {
        req = req.bearer_auth(token);
    }
    if let Some(body) = body {
        req = req.json(&body);
    }
    let resp = req
        .send()
        .await
        .map_err(|_| Fault::failed("Immich did not answer during setup."))?;
    let code = resp.status();
    let bytes = resp
        .bytes()
        .await
        .map_err(|_| Fault::failed("Immich did not answer during setup."))?;
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if !code.is_success() {
        return Err(refused(
            value["message"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map_or_else(|| code.as_u16().to_string(), str::to_owned),
        ));
    }
    Ok(value)
}
/// Admin account, Happy Bot's API key and the external library; the key.
pub(super) async fn account(
    address: &str,
    email: &str,
    name: &str,
    password: &str,
    pictures: &[String],
) -> Result<String> {
    let user = call(
        address,
        "POST",
        "/auth/admin-sign-up",
        Some(json!({"email":email,"name":name,"password":password})),
        "",
    )
    .await?;
    let login = call(
        address,
        "POST",
        "/auth/login",
        Some(json!({"email":email,"password":password})),
        "",
    )
    .await?;
    let token = login["accessToken"].as_str().unwrap_or_default().to_owned();
    let key = call(
        address,
        "POST",
        "/api-keys",
        Some(json!({"name":"Happy Bot photo search","permissions":immich::REQUIRED_PERMISSIONS})),
        &token,
    )
    .await?;
    if !pictures.is_empty() {
        let library = call(address, "POST", "/libraries", Some(json!({"ownerId":user["id"],"importPaths":pictures,"name":"Your pictures (read in place)"})), &token).await?;
        let id = library["id"].as_str().unwrap_or_default();
        call(
            address,
            "POST",
            &format!("/libraries/{id}/scan"),
            None,
            &token,
        )
        .await?;
    }
    key["secret"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| Fault::failed("Immich made no API key."))
}
fn password() -> Result<String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| store::storage())?;
    Ok(bytes
        .iter()
        .map(|b| ALPHABET[*b as usize % ALPHABET.len()] as char)
        .collect())
}
/// Install and start Immich and create the account; the `photos` settings.
pub(super) async fn set_up(
    email: &str,
    name: &str,
    password_text: &str,
    pictures: Vec<String>,
    progress: impl Fn(&str),
) -> Result {
    if !email.contains('@') || password_text.chars().count() < 8 || name.trim().is_empty() {
        return Err(Fault::invalid(
            "Give an email address, your name and a password of at least 8 characters for your Immich.",
        ));
    }
    let pictures: Vec<String> = pictures
        .into_iter()
        .filter(|p| PathBuf::from(p).is_absolute() && PathBuf::from(p).is_dir())
        .map(|p| {
            PathBuf::from(p)
                .to_string_lossy()
                .trim_end_matches('/')
                .to_owned()
        })
        .collect();
    let _guard = LOCK.lock().await;
    if state()["folder"].as_str().is_some_and(|f| !f.is_empty()) {
        return Err(Fault::invalid(
            "Happy Bot has already set up Immich. Remove it first to set it up again.",
        ));
    }
    let ready = readiness().await;
    if ready["ok"] != true {
        return Err(Fault::failed(ready["problem"].as_str().unwrap_or_default()));
    }
    let folder = platform::data_root().join("immich");
    for part in ["library", "postgres", "backups"] {
        store::mkdir(&folder.join(part)).map_err(|_| store::storage())?;
    }
    let port = units::free_port([2283])?;
    let current = json!({"folder":folder,"port":port,"compose":compose_command().await,"version":RELEASE,"pictures":pictures,"updated":store::now()});
    std::fs::write(folder.join("compose.yaml"), compose_text(port, &pictures))
        .map_err(|_| store::storage())?;
    store::replace(
        &folder.join(".env"),
        env_text(&folder, &password()?, RELEASE).as_bytes(),
    )?;
    save_state(&current)?;
    let steps = async {
        progress("Downloading Immich (several GB the first time)…");
        compose(
            &current,
            &["pull"],
            PULL_SECONDS,
            "Immich could not be downloaded. Check the internet connection and try again.",
        )
        .await?;
        progress("Starting Immich…");
        units::write(
            UNIT,
            &unit_text(&current),
            "A different service already uses Happy Bot's Immich unit name.",
        )
        .await?;
        let (ok, message) = units::systemctl(&["enable", "--now", UNIT]).await;
        if !ok {
            return Err(Fault::failed(format!(
                "Immich could not be started: {message}"
            )));
        }
        wait(&url(&current), START).await?;
        progress("Creating your Immich account…");
        account(
            &url(&current),
            email.trim(),
            name.trim(),
            password_text,
            &pictures,
        )
        .await
    };
    match steps.await {
        Ok(key) => Ok(
            json!({"enabled":true,"source":"immich","url":url(&current),"api_key":key,"library_folder":folder.join("library")}),
        ),
        Err(e) => {
            stop(&current, true).await;
            Err(e)
        }
    }
}
async fn stop(current: &Value, delete_data: bool) {
    units::remove(UNIT).await;
    let folder = PathBuf::from(current["folder"].as_str().unwrap_or_default());
    if !compose_of(current).is_empty() && folder.join("compose.yaml").exists() {
        let args: &[&str] = if delete_data {
            &["down", "--volumes", "--rmi", "all"]
        } else {
            &["down"]
        };
        let _ = compose(current, args, 300, "").await;
    }
    if delete_data && folder.is_absolute() && folder.file_name().is_some_and(|n| n == "immich") {
        units::remove_data("photo_service", &folder);
    }
    let _ = std::fs::remove_file(state_file());
}
/// Stop and remove Happy Bot's Immich. The picture folders are never
/// touched; Immich's own data only with `delete_data`.
pub(super) async fn remove(delete_data: bool) {
    let _guard = LOCK.lock().await;
    stop(&state(), delete_data).await;
}
/// `{"installed","version","url","running","pictures","folder"}`.
pub(super) async fn status() -> Value {
    let current = state();
    let Some(folder) = current["folder"].as_str().filter(|f| !f.is_empty()) else {
        return json!({"installed":false});
    };
    json!({"installed":true,"version":current["version"].as_str().unwrap_or(""),"url":url(&current),
        "running":units::active(UNIT).await,"pictures":current["pictures"].as_array().cloned().unwrap_or_default(),"folder":folder})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compose_file_is_local_and_read_only() {
        let text = compose_text(2290, &["/home/me/Pictures".into()]);
        assert!(text.contains("name: happy-bot-immich\n"));
        assert!(text.contains("      - '127.0.0.1:2290:2283'\n"));
        assert!(text.contains("      - \"/home/me/Pictures:/home/me/Pictures:ro\"\n    env_file:"));
        assert!(
            text.contains("image: ghcr.io/immich-app/immich-server:${IMMICH_VERSION:-release}")
        );
    }
}
