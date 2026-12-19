//! Happy Bot's own calendar server: recognition of an existing setup (the
//! reference's `state.json` and marked unit), refusals, the CLI status and
//! removal that keeps the calendars. Setup itself stops at Local Only before
//! any download; fake `systemctl` and `ip` stand in for the session.
use super::{fakes::*, *};

fn root_with_server(shared: bool) -> TempDir {
    let root = make_root();
    systemctl(root.path());
    program(
        root.path(),
        "ip",
        "echo '[{\"addr_info\":[{\"local\":\"192.168.1.20\"}]}]'",
    );
    let folder = root.path().join("data/happy-bot/radicale");
    fs::create_dir_all(folder.join("collections/collection-root/me")).unwrap();
    fs::write(
        folder.join("state.json"),
        json!({"port":5232,"user":"me","shared":shared}).to_string(),
    )
    .unwrap();
    let units = root.path().join("config/systemd/user");
    fs::create_dir_all(&units).unwrap();
    fs::write(
        units.join("happy-bot-radicale.service"),
        "[Unit]\nX-HappyBot=yes\n",
    )
    .unwrap();
    fs::set_permissions(
        units.join("happy-bot-radicale.service"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    root
}

#[test]
fn existing_server_is_recognized_shared_status_and_removed() {
    let root = root_with_server(true);
    let url = "https://127.0.0.1:5232/";
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        json!({"pim":{"dav":{"url":url,"user":"me","password":"p"}}}).to_string(),
    )
    .unwrap();
    let d = Daemon::start(root);
    let view = d.get("/pim");
    let r = &view["radicale"];
    assert_eq!(r["set_up"], true);
    assert_eq!(r["in_use"], true);
    assert_eq!(r["shared"], true);
    assert_eq!(r["user"], "me");
    assert_eq!(r["addresses"][0], "https://192.168.1.20:5232/");
    assert_eq!(r["job"], json!({"state":"idle","step":"","error":""}));
    let short = d.post(
        "/pim/radicale/share",
        json!({"share":true,"password":"short"}),
        400,
    );
    assert!(
        short["error"]
            .as_str()
            .unwrap()
            .contains("at least 8 characters")
    );
    let status = d.post("/services/radicale", json!({"action":"status"}), 200)["status"].clone();
    assert_eq!(status["address"], url);
    assert_eq!(status["running"], false);
    assert_eq!(status["other_devices"][0], "https://192.168.1.20:5232/");
    let after = d.post("/pim/radicale/remove", json!({}), 200);
    assert_eq!(after["radicale"]["set_up"], false);
    assert_eq!(
        after["dav"]["ready"], false,
        "the account in use is forgotten"
    );
    let units = d
        .root
        .path()
        .join("config/systemd/user/happy-bot-radicale.service");
    assert!(!units.exists());
    assert!(
        d.root
            .path()
            .join("data/happy-bot/radicale/collections/collection-root/me")
            .is_dir()
    );
    let state: Value = serde_json::from_slice(
        &fs::read(d.root.path().join("data/happy-bot/radicale/state.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(state, json!({"user":"me","removed":true}));
}

#[test]
fn setup_refusals() {
    let root = make_root();
    fs::write(root.path().join("config/happy-bot/config.json"), json!({"agent":{"local_only":true},"pim":{"dav":{"url":"https://dav.example.org/","user":"u","password":"p"}}}).to_string()).unwrap();
    let d = Daemon::start(root);
    let busy = d.post("/pim/radicale/setup", json!({}), 400);
    assert_eq!(
        busy["error"],
        "Disconnect your current calendar server first."
    );
    d.post("/pim/radicale/share", json!({"share":false}), 400);
    d.post("/pim/dav/remove", json!({}), 200);
    let started = d.post("/pim/radicale/setup", json!({}), 200);
    assert_eq!(started["radicale"]["job"]["state"], "working");
    let deadline = Instant::now() + Duration::from_secs(5);
    let job = loop {
        let job = d.get("/pim")["radicale"]["job"].clone();
        if job["state"] != "working" {
            break job;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(job["state"], "failed");
    assert!(!job["error"].as_str().unwrap().is_empty(), "{job}");
}

/// The CLI's `radicale`, `homeassistant` and `immich` commands against the
/// same isolated daemon. The CLI binary is built by `cargo test --workspace`;
/// a package-only run without it skips this check and says so.
#[test]
fn cli_service_commands() {
    let cli = Path::new(env!("CARGO_BIN_EXE_happy-bot-daemon")).with_file_name("happy-bot");
    if !cli.is_file() {
        eprintln!("skipped: build the happy-bot CLI (cargo test --workspace) to run this check");
        return;
    }
    let root = root_with_server(false);
    fs::write(root.path().join("config/happy-bot/config.json"), "{}").unwrap();
    let d = Daemon::start(root);
    let run = |args: &[&str]| {
        let out = Command::new(&cli)
            .env_clear()
            .env("PATH", d.root.path().join("bin"))
            .env("HOME", "/happy-bot-fixture/home")
            .env("XDG_RUNTIME_DIR", d.root.path().join("runtime"))
            .env("XDG_CONFIG_HOME", d.root.path().join("config"))
            .env("XDG_DATA_HOME", d.root.path().join("data"))
            .args(args)
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (code, out, err) = run(&["radicale", "status"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "{\n \"address\": \"http://127.0.0.1:5232/\",\n \"other_devices\": [],\n \"running\": false,\n \"set_up\": true,\n \"shared\": false\n}\n"
    );
    assert_eq!(run(&["radicale", "update"]).0, Some(1));
    assert_eq!(run(&["radicale", "remove", "--delete-data"]).0, Some(1));
    let (code, out, _) = run(&["radicale", "remove"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with(
        "Happy Bot's calendar server was removed; your calendars and contacts are kept in "
    ));
    let (code, out, _) = run(&["immich", "status"]);
    assert_eq!(
        (code, out.as_str()),
        (Some(0), "{\n \"installed\": false\n}\n")
    );
    let (code, _, err) = run(&["homeassistant", "update"]);
    assert_eq!(code, Some(1));
    assert!(
        err.contains("Happy Bot has not set up Home Assistant."),
        "{err}"
    );
}
