//! Happy Bot without a desktop (`--always-on`), from the outside.
//!
//! The daemon of these tests gets no display, no session bus and no desktop program, as
//! every contract test does, and the mode on top.
use super::{
    phone_files::{sum, upload},
    phone_fixture::*,
    turns::{answer, mock, request, tool},
    *,
};
use std::path::PathBuf;

const MODE: &[&str] = &["--always-on"];
const STARTS: &str = "This Happy Bot runs without a desktop, so ";

/// A daemon in the always-on mode with a scripted model and a Downloads folder.
fn started(change: Value) -> (std::net::TcpListener, Daemon, PathBuf) {
    let (server, root, mut config) = mock();
    let downloads = root.path().join("home/Downloads");
    fs::create_dir_all(&downloads).unwrap();
    config["folders"] = json!({"Downloads":downloads});
    for (key, value) in change.as_object().unwrap() {
        config[key] = value.clone();
    }
    (server, phone_daemon_with(root, config, MODE), downloads)
}

#[test]
fn the_session_starts_without_a_desktop_and_says_what_it_is() {
    let d = phone_daemon_with(make_root(), json!({}), MODE);
    for name in ["WAYLAND_DISPLAY", "DISPLAY"] {
        let environment = fs::read(format!("/proc/{}/environ", d.child.id())).unwrap();
        let set = environment
            .split(|b| *b == 0)
            .any(|entry| entry.starts_with(format!("{name}=").as_bytes()));
        assert!(!set, "{name} is set for the daemon");
    }
    // The self-check says what kind of computer this is and asks for no desktop.
    let checks = d.get("/check")["checks"].clone();
    let names: Vec<_> = checks
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"Desktop") && !names.contains(&"Typing into other apps"),
        "{names:?}"
    );
    let row = |name: &str| {
        checks
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
    };
    assert_eq!(row("Desktop").unwrap()["ok"], true);
    let helpers = row("Helper programs").unwrap()["detail"].as_str().unwrap();
    assert!(
        !helpers.contains("notify-send") && !helpers.contains("wpctl"),
        "{helpers}"
    );
    // The computer's own clients are told plainly what needs a screen.
    for (path, body) in [
        ("/open", json!({"location":"/tmp/x","id":"1"})),
        ("/screenshot", json!({})),
        ("/quick-settings", json!({"setting":"volume","value":30})),
        ("/app/show", json!({"action":"open"})),
    ] {
        let reply = d.post(path, body, 409);
        assert_eq!(reply["code"], "no_desktop", "{path}");
        let said = reply["error"].as_str().unwrap();
        assert!(said.starts_with(STARTS) && said.ends_with('.'), "{said}");
    }
    // A timer needs no program that shows notifications: paired phones are told.
    let timer = json!({"action":{"type":"command","target":"timer 5 minutes"}});
    d.post("/quick/activate", timer, 200);
    assert_eq!(
        d.get("/reminders")["reminders"].as_array().unwrap().len(),
        1
    );
    // Without the mode the same computer is asked for what a desktop has.
    let d = phone_daemon(json!({}));
    let checks = d.get("/check")["checks"].to_string();
    assert!(checks.contains("Typing into other apps") && !checks.contains("\"Desktop\""));
    assert!(checks.contains("notify-send"), "{checks}");
}

#[test]
fn the_assistant_is_offered_nothing_that_needs_a_desktop() {
    let (server, d, _) = started(json!({}));
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let turn = phone.post(
        "/v1/ask",
        json!({"request_id":"ask-0001","message":"What can you do?"}),
    );
    let (peer, body) = request(&server);
    let told = body["messages"][0]["content"].to_string();
    assert!(
        told.contains("has no desktop") && !told.contains("KDE Plasma desktop"),
        "{told}"
    );
    let offered: Vec<_> = body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap().to_owned())
        .collect();
    for name in [
        "read_text_file",
        "write_text_file",
        "set_reminder",
        "add_todo",
        "run_command",
    ] {
        assert!(
            offered.iter().any(|n| n == name),
            "{name} is missing: {offered:?}"
        );
    }
    for name in [
        "set_volume",
        "list_windows",
        "ui_press",
        "clipboard_text",
        "open_location",
        "send_notification",
        "session_action",
        "take_screenshot",
        "recent_notifications",
    ] {
        assert!(!offered.iter().any(|n| n == name), "{name} is offered");
    }
    answer(peer, "Plenty");
    let events = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
    assert_eq!(phone.stream(&events).last().unwrap().1["stop"], "answered");
    // A typed command is judged by its tool, and one that needs a desktop is not offered.
    let volume = json!({"action":{"type":"command","target":"volume 30"}});
    assert_eq!(d.post("/quick/activate", volume, 409)["code"], "no_desktop");
    assert!(phone.get("/v1/search?q=volume%2030")["command"].is_null());
    let timer = phone.get("/v1/search?q=timer%205%20minutes");
    assert!(timer["command"]["title"].is_string(), "{timer}");
}

#[test]
fn what_the_phone_may_not_approve_is_declined_at_once() {
    let (server, d, _) = started(json!({}));
    switch_on(&d);
    let phone = paired(&d, json!({"approve":false,"tools":false}));
    let folder = d.root.path().join("home/Documents/From the phone");
    let turn = phone.post(
        "/v1/ask",
        json!({"request_id":"ask-0001","message":"Make a folder"}),
    );
    let (mut peer, _) = request(&server);
    tool(&mut peer, "make_directory", json!({"path":folder}));
    drop(peer);
    let started = Instant::now();
    let events = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
    let all: Vec<_> = phone.stream(&events).map(|(_, event)| event).collect();
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "it waited for an answer"
    );
    assert!(
        !all.iter().any(|e| e["type"] == "approval_required"),
        "nobody was asked: {all:?}"
    );
    let said: String = all
        .iter()
        .filter(|e| e["type"] == "text_delta")
        .filter_map(|e| e["text"].as_str())
        .collect();
    assert_eq!(
        said,
        "Test phone may not approve this, and nobody can be asked at the computer, because this Happy Bot runs without a desktop. The requested action did not run."
    );
    let end = all.last().unwrap();
    assert_eq!(end["stop"], "answered", "{end}");
    assert_eq!(end["actions"][0]["outcome"], "declined", "{end}");
    assert!(!folder.exists());
    let log = fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl")).unwrap();
    assert!(
        log.contains("declined, nobody at the computer") && log.contains("Test phone"),
        "{log}"
    );
    // A phone that may approve changes does it without anybody at the computer.
    let other = paired(&d, json!({}));
    let turn = other.post(
        "/v1/ask",
        json!({"request_id":"ask-0002","message":"Make a folder"}),
    );
    let (mut peer, _) = request(&server);
    tool(&mut peer, "make_directory", json!({"path":folder}));
    drop(peer);
    let (peer, _) = request(&server);
    answer(peer, "Done");
    let events = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
    assert_eq!(other.stream(&events).last().unwrap().1["stop"], "answered");
    assert!(folder.is_dir());
}

#[test]
fn what_needs_a_desktop_says_so_and_the_rest_works() {
    let (_server, d, downloads) = started(json!({}));
    let opened = d.root.path().join("opened");
    fakes::program(
        d.root.path(),
        "xdg-open",
        &format!("echo \"$1\" >> '{}'", opened.display()),
    );
    switch_on(&d);
    let phone = paired(&d, json!({}));
    assert_eq!(phone.get("/v1/status")["desktop"], false);
    let refused = |method: &str, path: &str, body: Value| {
        let (status, reply) = phone.call(method, path, &body).unwrap();
        assert_eq!(
            (status, &reply["code"]),
            (409, &json!("no_desktop")),
            "{method} {path}: {reply}"
        );
        let said = reply["error"].as_str().unwrap();
        assert!(said.starts_with(STARTS) && said.ends_with('.'), "{said}");
    };
    for (method, path, body) in [
        ("POST", "/v1/open", json!({"url":"https://example.com"})),
        ("POST", "/v1/conversations/abcd1234/show", json!({})),
        ("GET", "/v1/window", Value::Null),
        ("POST", "/v1/window", json!({"window":"1"})),
        ("GET", "/v1/clipboard", Value::Null),
        (
            "POST",
            "/v1/clipboard",
            json!({"request_id":"clip-0001","text":"x"}),
        ),
        ("GET", "/v1/quick", Value::Null),
        ("POST", "/v1/quick", json!({"setting":"volume","value":30})),
        ("POST", "/v1/quick", json!({"setting":"lock","value":true})),
        ("GET", "/v1/media", Value::Null),
        ("POST", "/v1/media", json!({"player":"","action":"pause"})),
        ("GET", "/v1/missed", Value::Null),
        ("POST", "/v1/power", json!({"action":"lock"})),
        ("POST", "/v1/power", json!({"action":"restart"})),
        ("POST", "/v1/drawing/wallpaper", json!({"id":"abcd1234"})),
        (
            "POST",
            "/v1/commands",
            json!({"request_id":"cmd-0001","text":"volume 30"}),
        ),
    ] {
        refused(method, path, body);
    }
    // What needs no desktop works as always, also without a program for notifications.
    assert_eq!(
        phone.get("/v1/search?q=harbour")["hits"][0]["title"],
        "Harbour plan.pdf"
    );
    let command = json!({"request_id":"cmd-0002","text":"timer 5 minutes"});
    assert_eq!(phone.post("/v1/commands", command)["ok"], true);
    let reminder = json!({"request_id":"remind-01","text":"Tea","in_minutes":30});
    assert_eq!(phone.post("/v1/reminders", reminder)["ok"], true);
    assert_eq!(
        phone.get("/v1/reminders")["reminders"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    phone.post(
        "/v1/notes",
        json!({"request_id":"note-0001","text":"Buy bread"}),
    );
    phone.post(
        "/v1/tasks",
        json!({"request_id":"task-0001","text":"Call Ana"}),
    );
    assert_eq!(phone.get("/v1/tasks")["tasks"][0]["text"], "Call Ana");
    assert_eq!(phone.get("/v1/notes")["notes"].as_array().unwrap().len(), 1);
    assert!(phone.get("/v1/routines")["routines"].is_array());
    assert!(phone.get("/v1/system")["memory"]["total"].as_u64().unwrap() > 0);
    assert!(
        phone.get("/v1/history")["actions"]
            .as_array()
            .unwrap()
            .len()
            >= 3
    );
    // A file is saved, and nobody tries to show it on a screen that is not there.
    upload(&phone, "file-1", "Plan.txt", b"plan");
    let save = json!({"folder":downloads,"open":true});
    let saved = phone.post("/v1/uploads/file-1/save", save);
    assert_eq!(
        (&saved["opened"], &saved["sha256"]),
        (&json!(false), &json!(sum(b"plan")))
    );
    assert!(downloads.join("Plan.txt").is_file() && !opened.exists());
}

#[test]
fn a_computer_with_a_desktop_says_so_and_refuses_nothing_for_want_of_one() {
    let d = phone_daemon(json!({}));
    switch_on(&d);
    let phone = paired(&d, json!({}));
    assert_eq!(phone.get("/v1/status")["desktop"], true);
    let (status, reply) = phone.call("GET", "/v1/missed", &Value::Null).unwrap();
    assert_eq!(status, 200, "{reply}");
    let (_, reply) = phone
        .call(
            "POST",
            "/v1/commands",
            &json!({"request_id":"cmd-0001","text":"volume 30"}),
        )
        .unwrap();
    assert_ne!(reply["code"], "no_desktop", "{reply}");
}
