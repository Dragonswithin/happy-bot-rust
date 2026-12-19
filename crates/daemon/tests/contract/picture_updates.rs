//! The weekly picture generator update (`pictures/updates.rs`) against an
//! isolated daemon: a generator installed in the reference's unit format on
//! release `r1`, and a saved published model list that pins `r2`.
//!
//! `HAPPY_BOT_PICTURE_UPDATE_DELAY=0` makes the daemon's update loop check at
//! once. The new build is pre-placed, so nothing is downloaded; `systemctl`
//! is the shell fake from `picture_fixture.rs` and the loopback fixture plays
//! the generator with its bearer key. One test keeps the new build, the other
//! breaks the images API so the test picture fails and the old build returns.
use super::picture_fixture::*;
use super::*;
use std::path::PathBuf;

const OLD: &str = "r1";
const NEW: &str = "r2";

fn bundled() -> Value {
    serde_json::from_str(include_str!("../../src/linux/pictures/picture_models.json")).unwrap()
}
fn location(root: &Path) -> PathBuf {
    root.join("data/happy-bot/features/pictures")
}
/// An `r1` install, and a fresh published list naming `r2`.
fn installed(root: &Path, port: u16) {
    let place = location(root);
    for release in [OLD, NEW] {
        let dir = place.join(format!("sd-{release}-vulkan"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("sd-server"), "#!/bin/sh\n").unwrap();
    }
    fs::write(place.join("api-key"), "k3y\n").unwrap();
    let doc = bundled();
    let entry = doc["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "sdxs-512")
        .unwrap()
        .clone();
    fs::write(
        place.join("installed.json"),
        json!({"release":OLD,"build":"vulkan","model":entry}).to_string(),
    )
    .unwrap();
    let units = root.join("config/systemd/user");
    fs::create_dir_all(&units).unwrap();
    let unit = format!(
        "[Unit]\nDescription=Happy Bot pictures (SDXS-512)\nX-HappyBot=yes\nX-HappyBot-Model=sdxs-512\n[Service]\nWorkingDirectory={dir}/sd-{OLD}-vulkan\nExecStart=\"{dir}/sd-{OLD}-vulkan/sd-server\" \"--listen-ip\" \"127.0.0.1\" \"--listen-port\" \"{port}\" \"--api-key-file\" \"{dir}/api-key\" \"--steps\" \"1\"\nRestart=on-failure\n",
        dir = place.display()
    );
    let path = units.join("happy-bot-pictures.service");
    fs::write(&path, unit).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let mut published = doc;
    published["server"]["release"] = NEW.into();
    published["source"] = "project".into();
    published["checked_at"] = chrono::Utc::now().timestamp().into();
    let runtime = root.join("runtime/happy-bot");
    fs::create_dir_all(&runtime).unwrap();
    fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(runtime.join("picture-catalog.json"), published.to_string()).unwrap();
}
fn start(f: &Fixture) -> Daemon {
    let port = f.port;
    let d = launch_with(
        json!({}),
        move |root| installed(root, port),
        &[("HAPPY_BOT_PICTURE_UPDATE_DELAY", "0")],
    );
    *f.key.lock().unwrap() = Some(location(d.root.path()).join("api-key"));
    d
}
fn restarts(d: &Daemon) -> usize {
    fs::read_to_string(home(d).join("systemctl.log"))
        .unwrap_or_default()
        .matches("--user restart happy-bot-pictures.service")
        .count()
}
fn release(d: &Daemon) -> Value {
    let record: Value =
        serde_json::from_slice(&fs::read(location(d.root.path()).join("installed.json")).unwrap())
            .unwrap();
    record["release"].clone()
}
fn unit(d: &Daemon) -> String {
    fs::read_to_string(
        d.root
            .path()
            .join("config/systemd/user/happy-bot-pictures.service"),
    )
    .unwrap()
}

#[test]
fn a_newer_pinned_build_is_tested_then_kept_and_the_old_one_deleted() {
    let f = Fixture::start();
    let d = start(&f);
    let deadline = Instant::now() + Duration::from_secs(20);
    let place = location(d.root.path());
    while release(&d) != NEW || place.join(format!("sd-{OLD}-vulkan")).exists() {
        assert!(Instant::now() < deadline, "no update: {}", unit(&d));
        thread::sleep(Duration::from_millis(30));
    }
    assert!(place.join(format!("sd-{NEW}-vulkan/sd-server")).is_file());
    let text = unit(&d);
    assert!(
        text.contains(&format!("sd-{NEW}-vulkan/sd-server")),
        "{text}"
    );
    assert!(text.contains(&format!("\"--listen-port\" \"{}\"", f.port)));
    assert!(
        text.contains("X-HappyBot-Model=sdxs-512"),
        "the model stays"
    );
    assert_eq!(restarts(&d), 1);
    let test = f.requests("/v1/images/generations").pop().unwrap();
    assert_eq!(test["auth"], "Bearer k3y");
    let body: Value = serde_json::from_str(test["body"].as_str().unwrap()).unwrap();
    assert_eq!(body["size"], "256x256");
    let checked: Value =
        serde_json::from_slice(&fs::read(place.join("updates.json")).unwrap()).unwrap();
    assert!(checked["checked_at"].as_u64().unwrap() > 0);
}

#[test]
fn a_failing_build_puts_the_old_one_back() {
    let f = Fixture::start();
    f.broken.store(true, std::sync::atomic::Ordering::Relaxed);
    let d = start(&f);
    let deadline = Instant::now() + Duration::from_secs(20);
    while restarts(&d) < 2 {
        assert!(Instant::now() < deadline, "no rollback: {}", unit(&d));
        thread::sleep(Duration::from_millis(30));
    }
    let text = unit(&d);
    assert!(
        text.contains(&format!("sd-{OLD}-vulkan/sd-server")),
        "{text}"
    );
    assert_eq!(release(&d), OLD);
    let place = location(d.root.path());
    assert!(place.join(format!("sd-{OLD}-vulkan/sd-server")).is_file());
    assert_eq!(f.requests("/v1/images/generations").len(), 1);
    // Checked this week, so a later pass does nothing until next week.
    assert!(place.join("updates.json").is_file());
}

#[test]
fn an_install_from_before_the_record_is_brought_up_to_date() {
    let f = Fixture::start();
    let port = f.port;
    let d = launch_with(
        json!({}),
        move |root| {
            installed(root, port);
            let place = location(root);
            fs::remove_file(place.join("installed.json")).unwrap();
            fs::remove_dir_all(place.join(format!("sd-{NEW}-vulkan"))).unwrap();
            fs::rename(
                place.join(format!("sd-{OLD}-vulkan")),
                place.join(format!("sd-{OLD}")),
            )
            .unwrap();
            // The published list pins the installed release, so nothing is downloaded.
            let saved = root.join("runtime/happy-bot/picture-catalog.json");
            let mut doc: Value = serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap();
            doc["server"]["release"] = OLD.into();
            fs::write(&saved, doc.to_string()).unwrap();
        },
        &[("HAPPY_BOT_PICTURE_UPDATE_DELAY", "0")],
    );
    *f.key.lock().unwrap() = Some(location(d.root.path()).join("api-key"));
    let place = location(d.root.path());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !place.join("updates.json").is_file() {
        assert!(Instant::now() < deadline, "no check: {}", unit(&d));
        thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(release(&d), OLD);
    assert!(place.join(format!("sd-{OLD}-vulkan/sd-server")).is_file());
    assert!(!place.join(format!("sd-{OLD}")).exists());
    let text = unit(&d);
    assert!(
        text.contains(&format!("sd-{OLD}-vulkan/sd-server")),
        "{text}"
    );
    assert_eq!(restarts(&d), 1);
    assert!(f.requests("/v1/images/generations").is_empty());
}
