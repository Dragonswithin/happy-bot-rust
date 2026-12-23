//! Happy Bot without a desktop (`--always-on`), from the outside.
//!
//! The daemon of these tests gets no display, no session bus and no desktop program, as
//! every contract test does, and the mode on top.
use super::{phone_fixture::*, *};

const MODE: &[&str] = &["--always-on"];
const STARTS: &str = "This Happy Bot runs without a desktop, so ";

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
