//! Happy Bot's own calendar and contacts server (Radicale), for a user with
//! no CalDAV/CardDAV server (reference `radicale_setup.py`).
//!
//! Nothing runs until the user chooses it. Radicale (`PACKAGE`) is installed
//! into Happy Bot's private Python environment (`packages`) and runs as the
//! user unit `UNIT` (`X-HappyBot=yes`, part of the Rust session service).
//! Files live in `<data>/radicale` (0700; the `calendar` feature location):
//! `config`, `users` (one SHA-512 crypt hash made by the passlib Radicale
//! ships), `collections` (kept when the server is removed), `state.json`
//! (`port`, `user`, `shared`) and, while shared, `certificate.pem` and
//! `key.pem`. The shapes match the reference, so a server Happy Bot KDE set
//! up is recognized, shared and removed unchanged.
//!
//! By default it listens on 127.0.0.1 over plain HTTP. `share(true)` lets
//! the user's other devices sync with the password they typed: every
//! address over HTTPS with a self-signed certificate made with `openssl`,
//! which Happy Bot itself then trusts exactly (`pim.dav.certificate`).
//! Firewall rules are never changed. `remove` stops the server and deletes
//! its unit, keeping the calendars and contacts.
//!
//! `LOCK` serializes setup, sharing and removal. Setup blocks for an
//! install, so callers run it as a background job.
use super::{
    super::{
        api::{Fault, Result},
        packages, platform, process, store, units,
    },
    dav,
};
use happy_bot_core::schema::Dav;
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};
use tokio::{sync::Mutex, time::Instant};

const PACKAGE: &str = "radicale==3.9.2";
pub(super) const UNIT: &str = "happy-bot-radicale.service";
const START: Duration = Duration::from_secs(60);
const MIN_PASSWORD: usize = 8;
const COLLECTIONS: &str = r#"{"personal": {"tag": "VCALENDAR", "D:displayname": "Personal", "C:supported-calendar-component-set": "VEVENT,VTODO"}, "contacts": {"tag": "VADDRESSBOOK", "D:displayname": "Contacts"}}"#;
static LOCK: Mutex<()> = Mutex::const_new(());

pub(super) fn folder() -> PathBuf {
    platform::data_root().join("radicale")
}
pub(super) fn state() -> Value {
    store::json(&folder().join("state.json"), json!({}))
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}
pub(super) fn set_up(current: &Value) -> bool {
    current["port"].as_u64().is_some_and(|p| p > 0)
}
pub(super) fn own_url(current: &Value) -> String {
    format!(
        "{}://127.0.0.1:{}/",
        if current["shared"] == true {
            "https"
        } else {
            "http"
        },
        current["port"].as_u64().unwrap_or_default()
    )
}
fn certificate() -> PathBuf {
    folder().join("certificate.pem")
}
pub(super) fn config_text(current: &Value, base: &std::path::Path) -> String {
    let shared = current["shared"] == true;
    let host = if shared { "0.0.0.0" } else { "127.0.0.1" };
    let tls = if shared {
        format!(
            "ssl = True\ncertificate = {}\nkey = {}\n",
            base.join("certificate.pem").display(),
            base.join("key.pem").display()
        )
    } else {
        "ssl = False\n".into()
    };
    format!(
        "[server]\nhosts = {host}:{}\n{tls}max_connections = 8\n\n[auth]\ntype = htpasswd\nhtpasswd_filename = {}\nhtpasswd_encryption = sha512\ndelay = 2\n\n[rights]\ntype = owner_only\n\n[storage]\nfilesystem_folder = {}\npredefined_collections = {COLLECTIONS}\n\n[web]\ntype = internal\n\n[logging]\nlevel = warning\nmask_passwords = True\n",
        current["port"].as_u64().unwrap_or_default(),
        base.join("users").display(),
        base.join("collections").display()
    )
}
fn unit_text(python: &std::path::Path, config: &std::path::Path) -> String {
    format!(
        "[Unit]\nDescription=Happy Bot calendar & contacts (Radicale)\nX-HappyBot=yes\nX-HappyBotRust=yes\nPartOf={d}\n[Service]\nExecStart={} -m radicale --config {}\nUMask=0077\nRestart=on-failure\nRestartSec=5\n[Install]\nWantedBy={d}\n",
        units::quote(&python.to_string_lossy()),
        units::quote(&config.to_string_lossy()),
        d = units::DAEMON
    )
}
async fn hash(python: &std::path::Path, password: &str) -> Result<String> {
    let mut cmd = tokio::process::Command::new(python);
    cmd.args(["-c", "import sys; from passlib.hash import sha512_crypt; print(sha512_crypt.hash(sys.stdin.read()))"]);
    let out = process::run(&mut cmd, password.as_bytes(), 65536, 30)
        .await
        .ok()
        .filter(|o| o.success)
        .ok_or_else(|| Fault::failed("The calendar server's password could not be saved."))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
async fn write_files(current: &Value, python: &std::path::Path, password: &str) -> Result<()> {
    let base = folder();
    store::mkdir(&base.join("collections")).map_err(|_| store::storage())?;
    let user = current["user"].as_str().unwrap_or_default();
    store::replace(
        &base.join("users"),
        format!("{user}:{}\n", hash(python, password).await?).as_bytes(),
    )?;
    store::replace(&base.join("config"), config_text(current, &base).as_bytes())
}
async fn start(python: &std::path::Path) -> Result<()> {
    units::write(
        UNIT,
        &unit_text(python, &folder().join("config")),
        "A different service already uses Happy Bot's calendar server unit name.",
    )
    .await?;
    units::systemctl(&["enable", UNIT]).await;
    let (ok, message) = units::systemctl(&["restart", UNIT]).await;
    if !ok {
        return Err(Fault::failed(format!(
            "The calendar server could not be started: {message}"
        )));
    }
    Ok(())
}
/// This computer's IPv4 addresses on its networks.
async fn lan_addresses() -> Vec<String> {
    let Ok(text) = process::text("ip", &["-j", "-4", "address", "show", "scope", "global"]).await
    else {
        return vec![];
    };
    let listed: Value = serde_json::from_str(&text).unwrap_or_default();
    listed
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|e| e["addr_info"].as_array().cloned().unwrap_or_default())
        .filter_map(|i| i["local"].as_str().map(str::to_owned))
        .collect()
}
fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
        .collect()
}
/// Where the other devices reach the server while it is shared.
pub(super) async fn device_addresses(current: &Value) -> Vec<String> {
    if current["shared"] != true {
        return vec![];
    }
    let port = current["port"].as_u64().unwrap_or_default();
    let host = hostname();
    let mut names = lan_addresses().await;
    if !host.is_empty() {
        names.push(format!("{host}.local"));
    }
    names
        .into_iter()
        .map(|n| format!("https://{n}:{port}/"))
        .collect()
}
async fn make_certificate() -> Result<()> {
    let host = match hostname() {
        h if h.is_empty() => "localhost".to_owned(),
        h => h,
    };
    let mut names = vec![
        format!("DNS:{host}"),
        format!("DNS:{host}.local"),
        "DNS:localhost".into(),
        "IP:127.0.0.1".into(),
    ];
    names.extend(lan_addresses().await.into_iter().map(|a| format!("IP:{a}")));
    let mut cmd = process::command("openssl").map_err(|_| {
        Fault::failed(
            "Sharing needs the openssl command to make a certificate; install OpenSSL first.",
        )
    })?;
    let (key, cert) = (folder().join("key.pem"), certificate());
    cmd.args([
        "req",
        "-x509",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
        "-days",
        "3650",
        "-subj",
    ])
    .arg(format!("/CN={host}"))
    .arg("-addext")
    .arg(format!("subjectAltName={}", names.join(",")))
    .arg("-keyout")
    .arg(&key)
    .arg("-out")
    .arg(&cert);
    let ok = process::run(&mut cmd, &[], 1024 * 1024, 60)
        .await
        .is_ok_and(|o| o.success);
    if !ok {
        return Err(Fault::failed(
            "The certificate for sharing could not be made.",
        ));
    }
    use std::os::unix::fs::PermissionsExt;
    for p in [&key, &cert] {
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}
/// Log in (Radicale then makes the first calendar and address book) and
/// return the `pim.dav` account.
pub(super) async fn account(current: &Value, password: &str, wait: Duration) -> Result<Dav> {
    let certificate = if current["shared"] == true {
        certificate().to_string_lossy().into_owned()
    } else {
        String::new()
    };
    let mut account = Dav {
        url: own_url(current),
        user: current["user"].as_str().unwrap_or_default().into(),
        password: password.into(),
        certificate,
        ..Default::default()
    };
    let end = Instant::now() + wait;
    let found = loop {
        match dav::Server::new(&account, false)?.discover().await {
            Ok(found) => break found,
            Err(e) if e.code == "denied" || Instant::now() > end => {
                return Err(Fault::failed(format!(
                    "The calendar server did not answer: {}",
                    e.message
                )));
            }
            Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
        }
    };
    let urls = |key: &str| -> Vec<String> {
        found[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["url"].as_str().map(str::to_owned))
            .collect()
    };
    account.calendars = urls("calendars");
    account.address_books = urls("address_books");
    account.default_calendar = account
        .calendars
        .iter()
        .find(|u| u.trim_end_matches('/').ends_with("/personal"))
        .or(account.calendars.first())
        .cloned()
        .unwrap_or_default();
    Ok(account)
}
fn random_password() -> Result<String> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|_| store::storage())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
/// Install (or repair) and start the server for this computer only.
pub(super) async fn install(local_only: bool, progress: impl Fn(&str)) -> Result<Dav> {
    let _guard = LOCK.lock().await;
    progress("Installing Radicale");
    let python = tokio::task::spawn_blocking(move || packages::install(PACKAGE, local_only))
        .await
        .map_err(|_| Fault::failed("Could not install this feature."))??;
    let old = state();
    let port = match old["port"].as_u64().filter(|p| *p > 0) {
        Some(p) => p,
        None => u64::from(units::free_port([])?),
    };
    let user = old["user"]
        .as_str()
        .filter(|u| !u.is_empty())
        .map_or_else(platform::username, str::to_owned);
    let current = json!({"port":port,"user":user,"shared":false});
    let password = random_password()?;
    write_files(&current, &python, &password).await?;
    store::replace(&folder().join("state.json"), current.to_string().as_bytes())?;
    progress("Starting your calendar server");
    start(&python).await?;
    account(&current, &password, START).await
}
/// Let other devices sync (`on`, with their password) or keep it local.
pub(super) async fn share(on: bool, password: &str) -> Result<Dav> {
    let _guard = LOCK.lock().await;
    let mut current = state();
    if !set_up(&current) {
        return Err(Fault::invalid(
            "Happy Bot has not set up a calendar server.",
        ));
    }
    if on && password.chars().count() < MIN_PASSWORD {
        return Err(Fault::invalid(format!(
            "Choose a password of at least {MIN_PASSWORD} characters for your other devices."
        )));
    }
    let python = packages::python(PACKAGE);
    if on {
        make_certificate().await?;
    }
    current["shared"] = on.into();
    write_files(&current, &python, password).await?;
    store::replace(&folder().join("state.json"), current.to_string().as_bytes())?;
    start(&python).await?;
    account(&current, password, START).await
}
/// Stop the server and delete its unit; the calendars and contacts stay.
pub(super) async fn remove() -> Result<()> {
    let _guard = LOCK.lock().await;
    units::remove(UNIT).await;
    let current = state();
    if current.as_object().is_some_and(|o| !o.is_empty()) {
        store::replace(
            &folder().join("state.json"),
            json!({"user":current["user"].as_str().unwrap_or(""),"removed":true})
                .to_string()
                .as_bytes(),
        )?;
    }
    Ok(())
}
/// `happy-bot radicale status`.
pub(super) async fn status() -> Value {
    let current = state();
    let up = set_up(&current);
    json!({"set_up":up,"running":units::active(UNIT).await,"shared":current["shared"]==true,
        "address":if up { own_url(&current) } else { String::new() },"other_devices":device_addresses(&current).await})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_follows_sharing() {
        let base = std::path::Path::new("/d/radicale");
        let local = config_text(&json!({"port":5232,"shared":false}), base);
        assert!(local.starts_with("[server]\nhosts = 127.0.0.1:5232\nssl = False\n"));
        assert!(local.contains("htpasswd_filename = /d/radicale/users\n"));
        assert!(local.contains("predefined_collections = {\"personal\": {\"tag\": \"VCALENDAR\""));
        let shared = config_text(&json!({"port":5232,"shared":true}), base);
        assert!(shared.contains(
            "hosts = 0.0.0.0:5232\nssl = True\ncertificate = /d/radicale/certificate.pem\n"
        ));
        assert_eq!(
            own_url(&json!({"port":5232,"shared":true})),
            "https://127.0.0.1:5232/"
        );
    }
}
