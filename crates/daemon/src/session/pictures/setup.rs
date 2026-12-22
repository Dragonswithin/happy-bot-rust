//! Setting up, switching and removing Happy Bot's own picture generator
//! (reference `picture_setup.py` `SetupJob`, `start`, `wait_ready`,
//! `test_picture` and `remove`).
//!
//! `start` serves `POST /pictures/local`: it checks the model against what
//! `local::readiness` offers, Local Only and the session's user service
//! manager, then runs one background `pictures` job. The job conflicts with
//! the `storage` move (which pauses and repoints this unit under
//! `managed::PICTURE_LOCK`), so a move never sees a half-written unit, and
//! with the weekly `picture-update` job (`updates.rs`). `write_unit`,
//! `wait_ready` and `test_picture` are shared with that update. The
//! worker downloads what is missing, writes `happy-bot-pictures.service`
//! (keeping an existing unit's port), starts it, waits up to a minute for
//! `/v1/models` to answer with the key, records `installed.json`, optionally
//! keeps a test picture, and finally points the `pictures` settings at it and
//! shows "Make a picture" on the start screen. A failure leaves finished
//! downloads for a retry and stops a unit this job started.
//!
//! `remove` waits for neither job to run, then stops and disables the unit, deletes it and, when asked, the
//! downloads folder. A unit without the `X-HappyBot=yes` marker or owned by
//! someone else is never touched.
use super::{catalog, kept, local, show_start_button, unit, updates};
use crate::session::{
    Session,
    api::{Fault, Result},
    jobs::Work,
    managed, network, process, store,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{fs, net::TcpListener, path::Path, sync::Arc, time::Duration};

pub(super) const TEST_PROMPT: &str =
    "A friendly little robot waving hello in a sunny meadow, bright colours, simple cartoon style";
pub(super) const JOB: &str = "pictures";

fn setup_error(message: impl Into<String>) -> Fault {
    Fault::invalid(message)
}
async fn systemctl(args: &[&str]) -> Result<()> {
    let mut all = vec!["--user"];
    all.extend_from_slice(args);
    process::text("systemctl", &all)
        .await
        .map(|_| ())
        .map_err(|e| {
            setup_error(format!(
                "Could not configure the picture generator's service. {}",
                e.message
            ))
        })
}
async fn active() -> bool {
    process::text("systemctl", &["--user", "is-active", managed::PICTURES])
        .await
        .is_ok_and(|s| s.trim() == "active")
}
fn free_port() -> Result<u16> {
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|_| Fault::failed("Could not reserve a local port."))
}
/// Write the unit for this build and model; true when it changed.
pub(super) async fn write_unit(
    location: &Path,
    release: &str,
    kind: &str,
    entry: &Value,
) -> Result<bool> {
    let path = managed::dir().join(managed::PICTURES);
    let existing = managed::unit(managed::PICTURES);
    if existing.is_none() && (path.exists() || path.is_symlink()) {
        return Err(setup_error(
            "A different service already uses Happy Bot's picture generator unit name.",
        ));
    }
    let port = match existing.as_deref().and_then(unit::server) {
        Some(server) => server.port,
        None => free_port()?,
    };
    let memory = if kind == "vulkan" {
        crate::session::models::graphics_budget().await
    } else {
        local::ram()
    };
    let offload = entry["offload"] == true
        || memory < entry["memory_gib"].as_f64().unwrap_or(0.) * local::GIB;
    let text = unit::text(
        port,
        &unit::binary(location, release, kind),
        location,
        entry,
        offload,
    )?;
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(false);
    }
    store::mkdir(&managed::dir()).map_err(|_| store::storage())?;
    store::replace(&path, text.as_bytes())?;
    systemctl(&["daemon-reload"]).await?;
    Ok(true)
}
/// The running server's address once it answers with its key.
pub(super) async fn wait_ready(location: &Path) -> Result<String> {
    let port = managed::unit(managed::PICTURES)
        .as_deref()
        .and_then(unit::server)
        .map(|s| s.port)
        .ok_or_else(|| setup_error("The picture generator's service could not be read."))?;
    let endpoint = format!("http://127.0.0.1:{port}");
    let key = local::api_key(location)?;
    managed::wait_with(&endpoint, "/v1/models", Some(&key), Duration::from_secs(60))
        .await
        .map_err(|_| {
            setup_error("The picture generator did not start. Check that your graphics driver supports Vulkan, then retry setup.")
        })?;
    Ok(endpoint)
}
/// One small picture from the running server.
pub(super) async fn test_picture(endpoint: &str, key: &str, side: u32) -> Result<Vec<u8>> {
    let fail = |why: &str| {
        setup_error(format!(
            "The picture generator started but could not make a test picture: {why}"
        ))
    };
    let url = network::endpoint(&format!("{endpoint}/v1/images/generations"))?;
    let reply = network::client(&url, Duration::from_secs(1800))?
        .post(url)
        .bearer_auth(key)
        .json(&json!({"prompt":TEST_PROMPT,"size":format!("{side}x{side}"),"n":1}))
        .send()
        .await
        .map_err(|_| fail("it did not answer"))?;
    let bytes = network::read(reply, 64 * 1024 * 1024)
        .await
        .map_err(|e| fail(&e.message))?;
    let found: Value =
        serde_json::from_slice(&bytes).map_err(|_| fail("its answer was not JSON"))?;
    STANDARD
        .decode(found["data"][0]["b64_json"].as_str().unwrap_or_default())
        .ok()
        .filter(|d| !d.is_empty())
        .ok_or_else(|| fail("it answered without a picture"))
}
async fn run(s: &Arc<Session>, work: &Work, doc: &Value, entry: &Value, test: bool) -> Result {
    let config = s.settings().value.clone();
    let location = local::folder(&config);
    let kind = local::build_kind();
    let release = doc["server"]["release"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    local::prepare_server(s, work, &location, &doc["server"], kind).await?;
    local::download_model(s, work, &location, entry).await?;
    work.progress("Starting the picture generator", 0, 0)?;
    let was_running = active().await;
    let started = async {
        let _guard = managed::PICTURE_LOCK.lock().await;
        let changed = write_unit(&location, &release, kind, entry).await?;
        managed::control(if changed { "restart" } else { "start" }, managed::PICTURES).await?;
        wait_ready(&location).await
    }
    .await;
    let result = async {
        let endpoint = started?;
        let (place, chosen) = (location.clone(), entry.clone());
        let rel = release.clone();
        tokio::task::spawn_blocking(move || local::record(&place, &rel, kind, &chosen))
            .await
            .map_err(|_| store::storage())??;
        let key = local::api_key(&location)?;
        let id = entry["id"].as_str().unwrap_or_default().to_owned();
        let sample = if test {
            work.progress("Making a test picture (the first one takes longest)", 0, 0)?;
            let data = work.until_stop(test_picture(&endpoint, &key, 512)).await?;
            let details = json!({"prompt":TEST_PROMPT,"service":"local","model":id,"cost":0});
            let temporary = config.history_days <= 0 || s.settings().value.history_days <= 0;
            tokio::task::spawn_blocking(move || kept::keep(&data, details, temporary))
                .await
                .map_err(|_| store::storage())??
        } else {
            Value::Null
        };
        let (url, model) = (endpoint.clone(), id.clone());
        let session = s.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            session.profile().change(|doc| {
                let p = &mut doc["pictures"];
                for (k, v) in [
                    ("enabled", json!(true)),
                    ("service", json!("local")),
                    ("url", json!(url)),
                    ("api_key", json!(key)),
                    ("model", json!(model)),
                    ("own_server", json!(true)),
                    ("price", json!(0.0)),
                ] {
                    p[k] = v;
                }
                Ok(())
            })?;
            show_start_button(&session)
        })
        .await
        .map_err(|_| store::storage())??;
        let title = entry["title"].as_str().unwrap_or_default();
        let message = if test {
            format!("{title} is ready. Here is its first picture.")
        } else {
            format!("{title} is ready.")
        };
        Ok(json!({"ok":true,"picture":sample,"message":message}))
    }
    .await;
    if result.is_err() && !was_running && managed::unit(managed::PICTURES).is_some() {
        let _ = managed::control("stop", managed::PICTURES).await;
    }
    result
}
/// `POST /pictures/local`: set up the generator or switch its model.
pub(super) async fn start(s: Arc<Session>, model: String, test: bool) -> Result {
    let config = s.settings().value.clone();
    let doc = catalog::current();
    let ready = local::readiness(&config, &doc).await?;
    let entry = catalog::model(&doc, &model).cloned();
    let offered = ready["models"]
        .as_array()
        .is_some_and(|m| m.iter().any(|i| i["id"] == model.as_str()));
    let Some(entry) = entry.filter(|_| offered) else {
        return Err(setup_error(
            "Choose one of the picture models offered for this computer.",
        ));
    };
    if config.agent.local_only {
        return Err(setup_error(
            "Local only is on, so nothing can be downloaded. Turn it off first.",
        ));
    }
    if ready["ok"] != true {
        return Err(setup_error(ready["problem"].as_str().unwrap_or_default()));
    }
    if s.jobs.busy(&[JOB]) {
        return Err(setup_error(
            "The picture generator is already being set up.",
        ));
    }
    if s.jobs.busy(&[updates::JOB]) {
        return Err(setup_error(
            "The picture generator is being updated. Try again in a few minutes.",
        ));
    }
    if s.jobs.busy(&["storage"]) {
        return Err(setup_error(
            "Wait for the storage move to finish before starting this download.",
        ));
    }
    if crate::session::platform::files::program("systemctl").is_none() {
        return Err(setup_error(
            "Setting up the picture generator needs the desktop session's user service manager.",
        ));
    }
    let work = s
        .jobs
        .start(
            JOB,
            &["storage", updates::JOB],
            json!({"model":model,"message":"Preparing","completed":0,"total":0}),
        )
        .map_err(|_| {
            setup_error("Wait for the storage move to finish before starting this download.")
        })?;
    let shown = status(&s);
    tokio::spawn(async move {
        let result = run(&s, &work, &doc, &entry, test).await;
        work.finish(result.map_err(|e| {
            if e.message.is_empty() {
                setup_error("Setup failed. Retry, or choose an online service.")
            } else {
                e
            }
        }));
    });
    Ok(shown)
}
/// The setup job's progress, as `GET /pictures/local` and `setup` show it.
pub(super) fn status(s: &Session) -> Value {
    let mut v = s.jobs.status(JOB);
    if let Some(map) = v.as_object_mut() {
        map.remove("ok");
        map.entry("message").or_insert_with(|| "".into());
    }
    v
}
/// Stop and delete the unit; with `downloads`, also the generator's folder.
pub(super) async fn remove(s: &Session, downloads: bool) -> Result<()> {
    if s.jobs.busy(&[JOB, "storage", updates::JOB]) {
        return Err(setup_error(
            "Wait for the current setup or move to finish first.",
        ));
    }
    let _guard = managed::PICTURE_LOCK.lock().await;
    if managed::unit(managed::PICTURES).is_some() {
        let _ = process::text(
            "systemctl",
            &["--user", "disable", "--now", managed::PICTURES],
        )
        .await;
        let path = managed::dir().join(managed::PICTURES);
        fs::remove_file(&path).map_err(|_| store::storage())?;
        let _ = process::text("systemctl", &["--user", "daemon-reload"]).await;
    }
    let location = local::folder(&s.settings().value);
    if downloads && location.is_dir() && !location.is_symlink() {
        tokio::task::spawn_blocking(move || fs::remove_dir_all(location))
            .await
            .map_err(|_| store::storage())?
            .map_err(|_| store::storage())?;
    }
    Ok(())
}
