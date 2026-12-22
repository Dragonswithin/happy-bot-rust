//! Routine routes, tools and their systemd user units against an isolated daemon.
//!
//! `systemctl` on the test PATH is a fake that appends its arguments to
//! `systemctl.log` in the temporary root, so no real user manager is touched.
//! It answers every question about a unit with "on", except in the test of a
//! timer that was switched off, where it remembers each unit's state.
//! Units are written under the test's `XDG_CONFIG_HOME/systemd/user`. A fake
//! `happy-bot` on PATH fixes the launcher written into `ExecStart=`.
use super::doctor::check_row;
use super::turns::{answer, ask, mock, request, tool, utility};
use super::*;

const NAME: &str = "happy-bot-routine-theresa-gift-reminder-4f4d78-schedule";
const TIMER: &str = "[Unit]\nDescription=Assistant routine: Theresa gift reminder\nX-HappyBot=yes\n\n[Timer]\nOnCalendar=09-10 09:10\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n";

fn units(root: &Path) -> std::path::PathBuf {
    root.join("config/systemd/user")
}
/// What the daemon asked systemd to change. Questions about a unit's state
/// (`is-enabled`, `is-active`) are left out.
fn calls(d: &Daemon) -> String {
    fs::read_to_string(d.root.path().join("systemctl.log"))
        .unwrap_or_default()
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("--user is-"))
        .collect()
}
fn wait_for_activation(d: &Daemon, name: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let enable = format!("enable --now happy-bot-routine-{name}-");
    let retry = units(d.root.path()).join(".happy-bot-routine-retry.json");
    // The manager can finish and the marker vanish before the new status
    // is published. Wait for the daemon to confirm completion as well.
    while !calls(d).contains(&enable) || retry.exists() || d.get("/health")["pending_work"] != false
    {
        assert!(
            Instant::now() < deadline,
            "Activation still pending: {}",
            calls(d)
        );
        thread::sleep(Duration::from_millis(20));
    }
}
fn prepare(root: &TempDir) {
    utility(root, "systemctl", r#"echo "$*" >>systemctl.log"#);
    utility(root, "happy-bot", "exit 0");
}
fn put(d: &Daemon, settings: Value) -> Value {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into();
    let mut r = agent
        .put(format!("http://{}/settings", d.addr()))
        .header("Authorization", format!("Bearer {}", d.token))
        .header("Content-Type", "application/json")
        .send(json!({ "settings": settings }).to_string())
        .unwrap();
    serde_json::from_slice(&r.body_mut().read_to_vec().unwrap()).unwrap()
}
fn routine(request: &str, schedule: &str) -> Value {
    json!({"request":request,"schedule":schedule})
}

#[test]
fn cancelling_a_routine_before_approval_leaves_it_unstarted() {
    let (server, root, mut config) = mock();
    prepare(&root);
    config["approval_policy"] = json!("changes");
    let d = super::turns::launch(root, config);
    let mut stream = ask(&d, json!({"message":"Set up a schedule"}));
    let id = stream.next().unwrap()["conversation_id"].take();
    let (mut peer, _) = request(&server);
    tool(
        &mut peer,
        "save_routine",
        json!({"name":"Deferred","request":"Check","schedule":"daily"}),
    );
    stream.find(|e| e["type"] == "approval_required").unwrap();
    d.post("/cancel", json!({"conversation_id":id}), 200);
    assert_eq!(stream.last().unwrap()["stop"], "cancelled");
    assert_eq!(calls(&d), "");
    assert!(d.get("/settings")["settings"]["routines"]["Deferred"].is_null());
    let saved = d.get("/export")["data"]["conversations"][0]["messages"].take();
    assert!(
        saved.to_string().contains("Not run: the user cancelled."),
        "{saved}"
    );
}

#[test]
fn cancelling_a_committed_routine_records_the_result_and_stops_the_turn() {
    let (server, root, config) = mock();
    prepare(&root);
    utility(
        &root,
        "systemctl",
        r#"
echo "$*" >>systemctl.log
if [ "$2" = daemon-reload ]; then
    i=0
    while [ ! -f resume ] && [ "$i" -lt 150 ]; do
        /bin/sleep 0.02
        i=$((i+1))
    done
fi"#,
    );
    let d = super::turns::launch(root, config);
    let mut stream = ask(&d, json!({"message":"Set up a schedule"}));
    let id = stream.next().unwrap()["conversation_id"].take();
    let (mut peer, _) = request(&server);
    tool(
        &mut peer,
        "save_routine",
        json!({"name":"Committed","request":"Check","schedule":"daily"}),
    );
    for _ in 0..200 {
        if calls(&d).contains("daemon-reload") {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(calls(&d).contains("daemon-reload"));
    assert_eq!(
        d.post("/cancel", json!({"conversation_id":id}), 200)["cancelled"],
        true
    );
    fs::write(d.root.path().join("resume"), "").unwrap();
    let result = stream.find(|e| e["type"] == "tool_result").unwrap();
    assert_eq!(result["ok"], true, "{result}");
    let done = stream.last().unwrap();
    assert_eq!(done["stop"], "cancelled");
    assert_eq!(done["actions"][0]["outcome"], "done");
    assert!(calls(&d).contains("enable --now"));
    let saved = d.get("/export")["data"]["conversations"][0]["messages"].take();
    assert!(
        saved.to_string().contains("Saved the routine Committed"),
        "{saved}"
    );
    assert!(!saved.to_string().contains("Not run"));
}

/// The settings and units a user of the Python build brings along: one yearly
/// routine whose unit files are byte-identical to what that build wrote.
fn adopted(root: &TempDir) {
    prepare(root);
    let launcher = root.path().join("bin/happy-bot");
    let dir = units(root.path());
    fs::create_dir_all(&dir).unwrap();
    let service = format!(
        "[Unit]\nDescription=Assistant routine: Theresa gift reminder\nX-HappyBot=yes\n\n[Service]\nType=oneshot\nExecStart=\"{}\" \"ask\" \"--background\" \"--notify\" \"--\" \"Buy a gift\"\n",
        launcher.display()
    );
    fs::write(dir.join(format!("{NAME}.service")), service).unwrap();
    fs::write(dir.join(format!("{NAME}.timer")), TIMER).unwrap();
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        json!({"routines":{"Theresa gift reminder":routine("Buy a gift","09-10 09:10")}})
            .to_string(),
    )
    .unwrap();
}

#[test]
fn a_timer_that_was_switched_off_is_on_again_after_a_start() {
    let mut root = make_root();
    adopted(&root);
    // Remembers which units are on: a file per unit, and none to begin with.
    utility(
        &root,
        "systemctl",
        r#"echo "$*" >>systemctl.log
for unit; do :; done
case "$2" in
is-enabled) test -e "enabled-$unit" ;;
is-active) test -e "active-$unit" ;;
enable) : >"enabled-$unit"; : >"active-$unit" ;;
esac"#,
    );
    // What another program can leave behind: a timer that is off, one that is
    // stopped until the next login, and one that runs now but not after it.
    for left in [&[][..], &["enabled"], &["active"]] {
        for state in ["enabled", "active"] {
            let mark = root.path().join(format!("{state}-{NAME}.timer"));
            if left.contains(&state) {
                fs::write(mark, "").unwrap();
            } else {
                let _ = fs::remove_file(mark);
            }
        }
        let mut d = Daemon::start(root);
        wait_for_activation(&d, "theresa-gift-reminder");
        // Only a timer that was already running needs a restart.
        let restart = if left == ["active"] {
            format!("--user restart {NAME}.timer\n")
        } else {
            String::new()
        };
        assert_eq!(
            calls(&d),
            format!("--user daemon-reload\n--user enable --now {NAME}.timer\n{restart}"),
            "left {left:?}"
        );
        assert_eq!(check_row(&d, "Routines")["ok"], true);
        assert_eq!(
            fs::read_to_string(units(d.root.path()).join(format!("{NAME}.timer"))).unwrap(),
            TIMER
        );
        // The setup check names a timer that goes off later and changes nothing.
        fs::remove_file(d.root.path().join(format!("active-{NAME}.timer"))).unwrap();
        fs::remove_file(d.root.path().join("systemctl.log")).unwrap();
        let row = check_row(&d, "Routines");
        assert_eq!(row["ok"], false);
        assert!(row["detail"].as_str().unwrap().contains(NAME));
        assert!(row["fix"].as_str().unwrap().contains("Restart"));
        assert_eq!(calls(&d), "");
        d.stop();
        root = std::mem::replace(&mut d.root, make_root());
        fs::remove_file(root.path().join("systemctl.log")).unwrap();
    }
}

#[test]
fn briefing_and_unit_lifecycle() {
    let root = make_root();
    // An existing pair that is right and switched on stays untouched.
    adopted(&root);
    let dir = units(root.path());
    fs::write(dir.join("happy-bot-routine-foreign.timer"), "[Unit]\n").unwrap();
    let d = Daemon::start(root);
    thread::sleep(Duration::from_millis(400));
    assert_eq!(calls(&d), "", "startup sync must not touch unchanged units");
    let b = d.get("/routines/briefing?place=Saint%20Paul");
    assert_eq!(b["name"], "Morning briefing");
    assert_eq!(b["routine"]["schedule"], "*-*-* 07:30");
    assert_eq!(b["routine"]["enabled"], true);
    assert!(
        b["routine"]["request"]
            .as_str()
            .unwrap()
            .contains("weather in Saint Paul,")
    );

    // Adding a routine writes its pair and starts only that timer.
    let mut settings = d.get("/settings")["settings"].clone();
    settings["routines"][b["name"].as_str().unwrap()] = b["routine"].clone();
    let saved = put(&d, settings.clone());
    assert_eq!(saved["ok"], true, "{saved}");
    let added = "happy-bot-routine-morning-briefing-";
    let log = calls(&d);
    assert!(
        log.starts_with(
            "--user daemon-reload\n--user enable --now happy-bot-routine-morning-briefing-"
        ),
        "{log}"
    );
    assert_eq!(log.lines().count(), 2);
    let written: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .filter(|n| n.starts_with(added))
        .collect();
    assert_eq!(written.len(), 2, "{written:?}");
    assert_eq!(
        fs::read_to_string(dir.join(format!("{NAME}.timer"))).unwrap(),
        TIMER
    );

    // An invalid schedule is refused and changes nothing.
    settings = saved["settings"].clone();
    let mut bad = settings.clone();
    bad["routines"]["Broken"] = routine("x", "not a time");
    assert_eq!(put(&d, bad)["ok"], false);
    assert_eq!(calls(&d).lines().count(), 2);

    // Removing every routine disables and deletes only our marked units.
    fs::remove_file(d.root.path().join("systemctl.log")).unwrap();
    settings["routines"] = json!({});
    assert_eq!(put(&d, settings)["ok"], true);
    let log = calls(&d);
    assert!(
        log.contains(&format!("--user disable --now {NAME}.timer")),
        "{log}"
    );
    assert!(log.ends_with("--user daemon-reload\n"), "{log}");
    let left: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    assert_eq!(left, ["happy-bot-routine-foreign.timer"]);
}

#[test]
fn routine_tools_validate_and_sync() {
    let (server, root, mut c) = mock();
    prepare(&root);
    c["routines"] = json!({"Start work":routine("Open Kate","Mon..Fri 08:30")});
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        c.to_string(),
    )
    .unwrap();
    let d = Daemon::start(root);
    let mut stream = ask(&d, json!({"message":"Which routines do I have?"}));
    let (mut s, body) = request(&server);
    assert!(
        body.to_string().contains("- Start work: Open Kate"),
        "routines belong in the system prompt"
    );
    tool(&mut s, "list_routines", json!({}));
    let (s, body) = request(&server);
    assert!(
        body.to_string()
            .contains("Start work (on schedule 'Mon..Fri 08:30'): Open Kate")
    );
    answer(s, "One");
    stream.by_ref().for_each(drop);

    let mut stream = ask(&d, json!({"message":"Back up on Home"}));
    let (mut s, _) = request(&server);
    tool(
        &mut s,
        "save_routine",
        json!({"name":"Backup","request":"Back up","on_network":"Home"}),
    );
    let (s, body) = request(&server);
    assert!(
        body.to_string()
            .contains("Saved the routine Backup (on joining the network Home): Back up"),
        "{body}"
    );
    answer(s, "Saved");
    stream.by_ref().for_each(drop);
    let saved: Value = serde_json::from_slice(
        &fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["routines"]["Backup"]["on_network"], "Home");
    let unit = fs::read_dir(units(d.root.path()))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().ends_with("-network.service"))
        .unwrap();
    assert!(fs::read_to_string(unit).unwrap().contains(
        "\"routine-check\" \"--kind\" \"network\" \"--value\" \"Home\" \"--\" \"Backup\""
    ));
    assert!(calls(&d).contains("-network.timer"));

    // A schedule systemd would not understand fails the tool, not the turn.
    let mut stream = ask(&d, json!({"message":"Every blue moon"}));
    let (mut s, _) = request(&server);
    tool(
        &mut s,
        "save_routine",
        json!({"name":"Moon","request":"Howl","schedule":"blue moon"}),
    );
    let (s, body) = request(&server);
    assert!(
        body.to_string().contains("invalid calendar schedule"),
        "{body}"
    );
    answer(s, "No");
    stream.by_ref().for_each(drop);

    // Deleting is dangerous and waits for approval.
    let mut stream = ask(&d, json!({"message":"Delete Backup"}));
    let (mut s, _) = request(&server);
    tool(&mut s, "delete_routine", json!({"name":"Backup"}));
    let e = stream.find(|v| v["type"] == "approval_required").unwrap();
    assert_eq!(e["risk"], "danger");
    d.post("/approve", json!({"id":e["id"],"decision":"allow"}), 200);
    let (s, body) = request(&server);
    assert!(body.to_string().contains("Deleted the routine 'Backup'."));
    answer(s, "Gone");
    stream.by_ref().for_each(drop);
    assert!(calls(&d).contains("disable --now"));
    assert!(
        !fs::read_dir(units(d.root.path()))
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains("backup"))
    );
}

#[test]
fn import_replaces_scheduled_units_and_disables_old_timer() {
    let root = make_root();
    prepare(&root);
    let d = Daemon::start(root);
    let mut settings = d.get("/settings")["settings"].take();
    settings["routines"]["old"] = routine("Old request", "daily");
    assert_eq!(put(&d, settings)["ok"], true);
    let mut data = d.get("/export")["data"].take();
    data["settings"]["routines"] = json!({"new":routine("New request","weekly")});
    let result = d.post("/import", json!({"data":data}), 200);
    assert!(result.get("warning").is_none(), "{result}");
    let log = calls(&d);
    assert!(
        log.contains("disable --now happy-bot-routine-old-"),
        "{log}"
    );
    assert!(log.contains("enable --now happy-bot-routine-new-"), "{log}");
    let installed: Vec<_> = fs::read_dir(units(d.root.path()))
        .unwrap()
        .flatten()
        .map(|f| f.path())
        .collect();
    assert_eq!(installed.len(), 2);
    assert!(
        installed
            .iter()
            .all(|f| f.file_name().unwrap().to_string_lossy().contains("-new-"))
    );
}

#[test]
fn import_reports_retention_failures_without_losing_the_new_schedule() {
    let root = make_root();
    prepare(&root);
    let d = Daemon::start(root);
    let dir = d.root.path().join("data/happy-bot/conversations");
    fs::create_dir_all(&dir).unwrap();
    let original = dir.join("prior.json");
    let chat = json!({"version":1,"id":"prior","title":"Previous","created":1.,
                      "updated":1.,"messages":[],"events":[],"pinned":true});
    fs::write(&original, chat.to_string()).unwrap();
    let pictures = d.root.path().join("data/happy-bot/pictures/sessions");
    fs::create_dir_all(&pictures).unwrap();
    let gallery = pictures.join("gallery.json");
    fs::write(&gallery, r#"{"id":"gallery","pictures":[]}"#).unwrap();
    let mut data = d.get("/export")["data"].take();
    data["conversations"][0]["id"] = json!("disabled");
    data["settings"]["history_days"] = json!(0);
    data["settings"]["routines"] = json!({"new":routine("New request","weekly")});
    // All incoming records are excluded. The only write to history should
    // be cleanup of an existing chat, which can fail independently of import.
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    let result = d.post("/import", json!({"data":data}), 200);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(result["conversations_added"], 0);
    assert!(result["warning"].as_str().unwrap().contains("retention"));
    assert!(original.exists());
    assert!(!dir.join("disabled.json").exists());
    assert!(!gallery.exists(), "Picture cleanup should still run");
    assert!(calls(&d).contains("enable --now happy-bot-routine-new-"));
    assert_eq!(d.get("/export")["data"]["conversations"], json!([]));
    let settings = d.get("/settings")["settings"].take();
    assert_eq!(settings["history_days"], 0);
    assert_eq!(put(&d, settings)["ok"], true);
    assert!(!original.exists());
}

#[test]
fn import_counts_only_new_chats_inside_the_retention_window_or_pinned() {
    let d = Daemon::start(make_root());
    let mut data = d.get("/export")["data"].take();
    let chat = |id: &str, pinned| {
        json!({"version":1,"id":id,"title":"Archived","created":1.,
                            "updated":1.,"messages":[],"events":[],"pinned":pinned})
    };
    data["conversations"] = json!([
        chat("expired", false),
        chat("kept", true),
        chat("kept", true)
    ]);
    let result = d.post("/import", json!({"data":data}), 200);
    assert_eq!(result["conversations_added"], 1);
    let saved = d.get("/export")["data"]["conversations"].take();
    assert_eq!(saved.as_array().unwrap().len(), 1);
    assert_eq!(saved[0]["id"], "kept");
}

#[test]
fn delayed_activation_returns_saved_and_pending_then_completes() {
    let root = make_root();
    prepare(&root);
    utility(
        &root,
        "systemctl",
        r#"
if [ "$2" = daemon-reload ]; then
    while [ ! -f resume ]; do /bin/sleep 0.05; done
fi
echo "$*" >>systemctl.log"#,
    );
    let d = Daemon::start(root);
    let mut settings = d.get("/settings")["settings"].take();
    settings["routines"]["slow"] = routine("Slow request", "daily");
    let result = put(&d, settings);
    let pending = d.get("/health")["pending_work"].take();
    fs::write(d.root.path().join("resume"), "").unwrap();
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["pending"], true, "{result}");
    assert_eq!(pending, true);
    assert!(result["warning"].as_str().unwrap().contains("saved"));
    assert_eq!(
        d.get("/settings")["settings"]["routines"]["slow"]["request"],
        "Slow request"
    );
    wait_for_activation(&d, "slow");
    assert_eq!(check_row(&d, "Background service")["ok"], true);
}

#[test]
fn failed_activation_is_visible_and_retried_even_with_matching_unit_text() {
    for command in ["daemon-reload", "enable"] {
        let root = make_root();
        prepare(&root);
        utility(
            &root,
            "systemctl",
            &format!(
                r#"
echo "$*" >>systemctl.log
if [ "$2" = "{command}" ]; then
    echo "fixture {command} failure" >&2
    exit 1
fi"#
            ),
        );
        let mut d = Daemon::start(root);
        let mut settings = d.get("/settings")["settings"].take();
        settings["routines"]["daily"] = routine("Check the calendar", "daily");
        let saved = put(&d, settings);
        assert_eq!(saved["ok"], true);
        assert!(
            saved["warning"].as_str().unwrap().contains("fixture"),
            "{saved}"
        );
        d.get("/context?kind=session");
        let health = d.get("/health");
        assert!(health["last_error"].as_str().unwrap().contains("fixture"));
        assert_ne!(health["last_activity_at"], "");
        assert_eq!(health["last_context_kind"], "session");
        assert_eq!(check_row(&d, "Background service")["ok"], false);
        assert_eq!(check_row(&d, "Routines")["ok"], false);

        d.stop();
        fs::remove_file(d.root.path().join("systemctl.log")).unwrap();
        prepare(&d.root);
        let next = Daemon::start(std::mem::replace(&mut d.root, make_root()));
        wait_for_activation(&next, "daily");
        assert_eq!(check_row(&next, "Background service")["ok"], true);
        assert_eq!(check_row(&next, "Routines")["ok"], true);
        for unit in fs::read_dir(units(next.root.path())).unwrap().flatten() {
            fs::remove_file(unit.path()).unwrap();
        }
        let missing = check_row(&next, "Routines");
        assert_eq!(missing["ok"], false);
        assert!(missing["detail"].as_str().unwrap().contains("missing"));
    }
}

#[test]
fn failed_disable_keeps_the_unit_for_an_explicit_retry() {
    let root = make_root();
    prepare(&root);
    let d = Daemon::start(root);
    let mut settings = d.get("/settings")["settings"].take();
    settings["routines"]["old"] = routine("Check the calendar", "daily");
    let mut saved = put(&d, settings)["settings"].take();
    saved["routines"] = json!({});
    utility(
        &d.root,
        "systemctl",
        r#"if [ "$2" = disable ]; then exit 1; fi"#,
    );
    let response = put(&d, saved);
    assert!(response["warning"].as_str().unwrap().contains("disable"));
    let dir = units(d.root.path());
    assert!(
        fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|f| f.path().extension().is_some_and(|e| e == "timer"))
    );
    prepare(&d.root);
    let retried = put(&d, response["settings"].clone());
    assert!(retried.get("warning").is_none(), "{retried}");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
}

struct Headphones;
#[zbus::interface(name = "org.bluez.Device1")]
impl Headphones {
    #[zbus(property)]
    fn alias(&self) -> &str {
        "Desk Headphones"
    }
}

#[test]
fn bluetooth_and_power_events_use_the_current_enabled_requests_on_a_private_bus() {
    use std::collections::HashMap;
    use zbus::zvariant::Value as V;
    let root = make_root();
    let Some(_bus) = super::system_tools::private_bus(root.path()) else {
        eprintln!("dbus-daemon is unavailable");
        return;
    };
    let address = format!("unix:path={}", root.path().join("fixture-bus").display());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let device = "/org/bluez/hci0/dev_01";
    let conn = runtime.block_on(async {
        zbus::connection::Builder::address(address.as_str())
            .unwrap()
            .name("org.bluez")
            .unwrap()
            .name("org.freedesktop.UPower")
            .unwrap()
            .serve_at(device, Headphones)
            .unwrap()
            .build()
            .await
            .unwrap()
    });
    let signal = |path: &str, interface: &str, key: &str, state: bool| {
        let changes = HashMap::from([(key, V::Bool(state))]);
        runtime
            .block_on(conn.emit_signal(
                None::<&str>,
                path,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                &(interface, changes, Vec::<String>::new()),
            ))
            .unwrap();
    };
    let emit = |on| {
        signal(device, "org.bluez.Device1", "Connected", on);
        signal(
            "/org/freedesktop/UPower",
            "org.freedesktop.UPower",
            "OnBattery",
            on,
        );
    };
    let mut cmd = command(root.path(), "0");
    cmd.env("DBUS_SYSTEM_BUS_ADDRESS", &address);
    utility(&root, "happy-bot", r#"printf '%s\n' "$*" >>events.log"#);
    let d = Daemon::start_command(root, cmd);
    let mut settings = d.get("/settings")["settings"].take();
    settings["routines"] = json!({
        "listen":{"request":"Start my music","on_device":"PHONE"},
        "battery":{"request":"Check the battery","on_battery_power":true},
        "other":{"request":"Ignore me","on_device":"keyboard"},
        "off":{"request":"Skip me","enabled":false,"on_battery_power":true}
    });
    assert_eq!(put(&d, settings)["ok"], true);
    let log = || fs::read_to_string(d.root.path().join("events.log")).unwrap_or_default();
    thread::sleep(Duration::from_millis(160));
    emit(false);
    thread::sleep(Duration::from_millis(100));
    assert!(log().is_empty());
    let start = Instant::now();
    while log().lines().count() < 2 {
        emit(true);
        thread::sleep(Duration::from_millis(60));
        assert!(start.elapsed() < Duration::from_secs(4), "{}", log());
    }
    emit(true);
    thread::sleep(Duration::from_millis(120));
    let lines = log();
    assert_eq!(lines.lines().count(), 2, "{lines}");
    assert!(lines.contains("ask --background --notify -- Start my music"));
    assert!(lines.contains("ask --background --notify -- Check the battery"));
}
