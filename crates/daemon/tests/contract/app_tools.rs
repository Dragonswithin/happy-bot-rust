//! Process-level tests of the application, software, places and web-page tools.
//!
//! Each test runs the real daemon with a scripted model (the loopback listener below) and
//! drives tools through ordinary assistant turns. Host programs are fake shell scripts in the
//! private `bin` folder (the daemon's whole `PATH`), and they only record their arguments in
//! the temporary root. Desktop entries, autostart entries, browser bookmarks and the menu
//! cache live under private HOME and XDG folders. Public tool successes are tested with a
//! task-local loopback fixture in tools/public/fixture.rs. The real process always rejects
//! loopback for public lookups. No test needs internet access or opens a real application.
//! `turn` is shared with `phone_tools.rs`.
use super::*;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
};

pub(super) fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

/// Start the daemon with a scripted model, private data folders and extra environment.
pub(super) fn start(root: TempDir, extra: &[(&str, String)]) -> (Daemon, TcpListener) {
    start_with(root, extra, json!({}))
}

/// `start` with these `agent` settings.
pub(super) fn start_with(
    root: TempDir,
    extra: &[(&str, String)],
    agent: Value,
) -> (Daemon, TcpListener) {
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = json!({"models":{"bot":{"model":"small","provider":"openai_compatible",
        "base_url":format!("http://{}/v1",model.local_addr().unwrap()),"api_key":"Secret-Model-Key",
        "context_window":16384}},"model_order":["bot"],"agent":agent});
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let mut cmd = command(root.path(), "0");
    cmd.env("HOME", root.path().join("home"))
        .env("XDG_DATA_DIRS", root.path().join("share"));
    for (k, v) in extra {
        cmd.env(k, v);
    }
    fs::create_dir_all(root.path().join("home")).unwrap();
    let d = Daemon::start_command(root, cmd);
    assert_eq!(d.get("/health")["status"], "idle");
    (d, model)
}

fn model_request(listener: &TcpListener) -> (TcpStream, Value) {
    let mut stream = super::model_connection(listener, Duration::from_secs(20));
    let mut reader = BufReader::new(&mut stream);
    let mut size = 0;
    for line in (&mut reader).lines() {
        let line = line.unwrap();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.to_lowercase().strip_prefix("content-length: ") {
            size = v.parse().unwrap();
        }
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body).unwrap();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    (stream, serde_json::from_slice(&body).unwrap())
}

/// One step of a scripted turn: a tool call and, for a gated call, the user's decision.
pub(super) struct Step<'a>(pub &'a str, pub Value, pub Option<&'a str>);

/// Run one assistant turn in which the model calls each step's tool in order. Returns each
/// tool_result event, and the start event's offered tool names.
pub(super) fn turn(d: &Daemon, model: &TcpListener, steps: &[Step]) -> (Vec<Value>, Vec<Value>) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(40)))
        .build()
        .into();
    let res = agent
        .post(format!("http://{}/ask", d.addr()))
        .header("Authorization", format!("Bearer {}", d.token))
        .header("Content-Type", "application/json")
        .send(json!({"message":"fixture request"}).to_string())
        .unwrap();
    let mut events = BufReader::new(res.into_body().into_reader())
        .lines()
        .filter_map(|row| serde_json::from_str::<Value>(row.ok()?.strip_prefix("data: ")?).ok());
    let start = events.find(|e| e["type"] == "start").unwrap();
    let offered = start["tools"].as_array().cloned().unwrap_or_default();
    let mut results = Vec::new();
    let mut open = Vec::new();
    for Step(name, args, decision) in steps {
        let (mut s, _) = model_request(model);
        let row = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":format!("call_{}", results.len()),
            "function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]});
        write!(s, "data: {row}\n\ndata: [DONE]\n\n").unwrap();
        open.push(s);
        if let Some(decision) = decision {
            let e = events.find(|e| e["type"] == "approval_required").unwrap();
            assert_eq!(e["tool"], *name);
            assert_eq!(e["risk"], "danger", "{e}");
            assert_eq!(e["can_remember"], false);
            d.post("/approve", json!({"id":e["id"],"decision":decision}), 200);
        }
        results.push(events.find(|e| e["type"] == "tool_result").unwrap());
    }
    if !results
        .iter()
        .any(|r| r["ok"] == false && r["text"].as_str().is_some_and(|t| t.contains("declined")))
    {
        let (mut s, _) = model_request(model);
        let row = json!({"choices":[{"delta":{"content":"Done"},"finish_reason":"stop"}]});
        write!(s, "data: {row}\n\ndata: [DONE]\n\n").unwrap();
        open.push(s);
    }
    events.for_each(drop);
    (results, offered)
}

/// Read a file a detached fake program writes, waiting briefly for it to appear.
fn written(path: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && !text.is_empty()
        {
            return text;
        }
        assert!(
            Instant::now() < deadline,
            "{} was not written: {:?}",
            path.display(),
            fs::read_dir(path.parent().unwrap())
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect::<Vec<_>>()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn text(result: &Value) -> &str {
    result["text"].as_str().unwrap()
}

#[test]
fn applications_launchers_defaults_and_autostart_run_through_turns() {
    let root = make_root();
    let r = root.path().to_owned();
    let apps = r.join("data/applications");
    fs::create_dir_all(&apps).unwrap();
    fs::write(
        apps.join("fixturepad.desktop"),
        "[Desktop Entry]\nType=Application\nName=Fixturepad\nGenericName=Fixture Editor\nExec=fixturepad %U\n",
    )
    .unwrap();
    script(
        &r,
        "gio",
        r#"case "$1" in
launch) echo "$2" >launched;;
trash) /usr/bin/mkdir -p trash; /usr/bin/mv "$3" trash/;;
*) exit 9;;
esac"#,
    );
    script(
        &r,
        "xdg-mime",
        r#"case "$1" in
query) f=mime-$(echo "$3" | /usr/bin/tr / _); test -f "$f" && /usr/bin/cat "$f"; exit 0;;
default) shift; app=$1; shift; for t; do echo "$app" >"mime-$(echo "$t" | /usr/bin/tr / _)"; done;;
esac"#,
    );
    script(
        &r,
        "konsole",
        &format!(
            r#"pwd >{0}/terminal-cwd; echo "$@" >{0}/terminal-args"#,
            r.display()
        ),
    );
    script(
        &r,
        "systemctl",
        r#"echo "$@" >>systemctl.log; test "$2" = show-environment && echo XDG_DATA_DIRS=/fixture/share; exit 0"#,
    );
    script(
        &r,
        "kbuildsycoca6",
        r#"/usr/bin/mkdir -p "$HOME/.cache"; echo "$XDG_DATA_DIRS" >sycoca-dirs
printf 'x\000f\000i\000x\000t\000u\000r\000e\000p\000a\000d' >"$HOME/.cache/ksycoca6_fixture""#,
    );
    let (d, model) = start(root, &[]);
    let entry = r.join("data/applications/fixturepad.desktop");
    let (results, _) = turn(
        &d,
        &model,
        &[
            Step("list_applications", json!({"query":"fixture"}), None),
            Step("launch_application", json!({"name":"fixturepad"}), None),
            Step(
                "set_default_application",
                json!({"kind":"pdf","application":"Fixturepad"}),
                None,
            ),
            Step("default_applications", json!({"kind":"pdf"}), None),
            Step("add_autostart", json!({"application":"Fixturepad"}), None),
            Step("list_autostart", json!({}), None),
            Step(
                "remove_autostart",
                json!({"entry":"fixture"}),
                Some("allow"),
            ),
            Step("open_terminal", json!({"folder":r.join("data")}), None),
            Step("verify_app_install", json!({"name":"Fixturepad"}), None),
            Step("refresh_app_menu", json!({"name":"Fixturepad"}), None),
            Step("launch_application", json!({"name":"nothing-here"}), None),
        ],
    );
    assert!(
        text(&results[0]).starts_with(
            "Fixturepad (Fixture Editor)  [fixturepad.desktop]\nThese are desktop launchers."
        ),
        "{}",
        results[0]
    );
    assert_eq!(text(&results[1]), "Started Fixturepad.");
    assert_eq!(written(&r.join("launched")).trim(), entry.to_str().unwrap());
    assert_eq!(text(&results[2]), "Fixturepad now opens pdf.");
    assert_eq!(text(&results[3]), "pdf: fixturepad.desktop");
    assert_eq!(text(&results[4]), "Fixturepad will start at login.");
    assert_eq!(
        text(&results[5]),
        "Starts at login:\nFixturepad [fixturepad.desktop]"
    );
    assert_eq!(
        text(&results[6]),
        "fixturepad no longer starts at login (its entry is in the trash)."
    );
    assert!(r.join("trash/fixturepad.desktop").is_file());
    assert!(!r.join("config/autostart/fixturepad.desktop").exists());
    assert_eq!(
        text(&results[7]),
        format!("Opened a terminal in {}.", r.join("data").display())
    );
    assert_eq!(
        written(&r.join("terminal-args")).trim(),
        format!("--workdir {}", r.join("data").display())
    );
    assert_eq!(
        written(&r.join("terminal-cwd")).trim(),
        r.join("data").to_str().unwrap()
    );
    assert_eq!(
        text(&results[8]),
        format!(
            "Found Fixturepad: launcher entry {}.\nThe Plasma shell is not running, so the launcher could not be checked.",
            entry.display()
        )
    );
    assert_eq!(
        text(&results[9]),
        "Rebuilt the application menu cache. Fixturepad is in it. Open it from the application launcher by \
         searching for “Fixturepad”."
    );
    assert!(
        fs::read_to_string(r.join("sycoca-dirs"))
            .unwrap()
            .contains("/fixture/share")
    );
    assert_eq!(results[10]["ok"], false);
    assert!(text(&results[10]).starts_with("no installed application matches 'nothing-here'."));
}

#[test]
fn software_sources_are_checked_independently_and_never_changed() {
    let root = make_root();
    let r = root.path().to_owned();
    script(
        &r,
        "pacman",
        r#"echo "$@" >>pacman.log
case "$1" in
-Ss) printf 'extra/fixturepad 1.0-1 [installed]\n    A fixture editor\nextra/fixturepad-extras 2.0-1\n    Extras\n';;
-Q) echo 'fixturepad 1.0-1';;
-Qqo) exit 1;;
*) exit 9;;
esac"#,
    );
    script(
        &r,
        "flatpak",
        r#"echo "$@" >>flatpak.log
case "$1" in
search) echo 'error: remote fixture is broken' >&2; exit 1;;
list) exit 0;;
remote-ls) exit 0;;
info) printf '[Context]\nshared=network;\n';;
override) exit 0;;
*) exit 9;;
esac"#,
    );
    script(&r, "checkupdates", "echo 'linux 6.1-1 -> 6.2-1'");
    script(
        &r,
        "fwupdmgr",
        r#"echo '{"Devices":[{"Name":"Fixture Dock","Version":"1.0","Flags":["require-ac"],"Releases":[{"Version":"1.2"}]}]}'"#,
    );
    let (d, model) = start(root, &[]);
    let (results, _) = turn(
        &d,
        &model,
        &[
            Step("search_software", json!({"query":"fixturepad"}), None),
            Step(
                "search_software",
                json!({"query":"fixturepad","operation":"remove"}),
                None,
            ),
            Step("check_updates", json!({}), None),
            Step(
                "flatpak_permissions",
                json!({"app":"org.fixture.Pad"}),
                None,
            ),
            Step(
                "set_flatpak_permission",
                json!({"app":"org.fixture.Pad","permission":"--share=network"}),
                None,
            ),
            Step(
                "set_flatpak_permission",
                json!({"app":"org.fixture.Pad","permission":"--filesystem=/;x"}),
                None,
            ),
            Step("firmware_updates", json!({}), None),
        ],
    );
    let search = &results[0];
    assert_eq!(search["show_text"], true);
    assert_eq!(
        text(search),
        "Package: fixturepad\nInstalled: fixturepad 1.0-1 [local pacman database]\n\
         Available in distribution repositories: fixturepad 1.0-1 [extra]\n\
         Catalog description (extra): A fixture editor\nCould not check AUR results: yay is unavailable.\n\
         Could not check Flatpak remotes: error: remote fixture is broken"
    );
    let removal = text(&results[1]);
    assert!(
        removal.contains("Repository availability was not checked."),
        "{removal}"
    );
    let log = fs::read_to_string(r.join("pacman.log")).unwrap();
    assert!(
        log.lines()
            .all(|l| matches!(l.split(' ').next(), Some("-Ss" | "-Q" | "-Qqo"))),
        "{log}"
    );
    assert!(
        text(&results[2]).starts_with(
            "1 update waiting: 1 from distribution\ndistribution:\n  linux 6.1-1 -> 6.2-1\n\
             Could not check: AUR (offline, or the source is not set up).\n\
             The kernel is among them: a restart will be needed afterwards."
        ),
        "{}",
        results[2]
    );
    assert_eq!(text(&results[3]), "[Context]\nshared=network;");
    assert_eq!(
        text(&results[4]),
        "Applied --share=network to org.fixture.Pad for this user. Restart the app for it to take effect."
    );
    assert_eq!(results[5]["ok"], false);
    let flatpak = fs::read_to_string(r.join("flatpak.log")).unwrap();
    assert_eq!(
        flatpak
            .lines()
            .filter(|l| l.starts_with("override"))
            .collect::<Vec<_>>(),
        ["override --user --share=network org.fixture.Pad"]
    );
    assert_eq!(
        text(&results[6]),
        "Device name: Fixture Dock\nInstalled version: 1.0\nAvailable firmware: 1.2\nRequires external AC power."
    );
}

#[test]
fn public_tools_reject_invalid_requests_and_bookmarks_use_local_data() {
    let root = make_root();
    let r = root.path().to_owned();
    let marks = r.join("config/chromium/Default");
    fs::create_dir_all(&marks).unwrap();
    fs::write(
        marks.join("Bookmarks"),
        json!({"roots":{"bookmark_bar":{"type":"folder","children":[
            {"type":"url","name":"Fixture Docs","url":"https://docs.example/fixture"},
            {"type":"url","name":"Other","url":"https://other.example/"}]}}})
        .to_string(),
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    // A regular daemon must ignore the old debug override in both profiles.
    let (d, model) = start(root, &[("HAPPY_BOT_TEST_PUBLIC_ORIGIN", origin.clone())]);
    let (results, offered) = turn(
        &d,
        &model,
        &[
            Step("weather", json!({}), None),
            Step("find_place", json!({}), None),
            Step("directions", json!({}), None),
            Step(
                "read_web_page",
                json!({"url":format!("{origin}/page")}),
                None,
            ),
            Step("browser_bookmarks", json!({"contains":"fixture"}), None),
        ],
    );
    for name in ["weather", "find_place", "directions", "read_web_page"] {
        assert!(offered.contains(&json!(name)), "{name}");
    }
    assert_eq!(text(&results[0]), "Missing place.");
    assert_eq!(text(&results[1]), "Missing query.");
    assert_eq!(text(&results[2]), "Missing destination.");
    assert_eq!(
        text(&results[3]),
        "the page could not be fetched: The resolved address is outside the allowed network."
    );
    assert_eq!(
        text(&results[4]),
        "Fixture Docs  https://docs.example/fixture  [Chromium]"
    );
    assert_no_requests(&listener);
}

fn assert_no_requests(listener: &TcpListener) {
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn local_only_withholds_public_lookups() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let (d, model) = start_with(make_root(), &[], json!({"local_only":true}));
    let (results, offered) = turn(
        &d,
        &model,
        &[
            Step(
                "read_web_page",
                json!({"url":format!("{origin}/page")}),
                None,
            ),
            Step("ring_phone", json!({}), None),
        ],
    );
    for name in ["weather", "find_place", "directions", "read_web_page"] {
        assert!(!offered.contains(&json!(name)), "{name}");
    }
    assert!(offered.contains(&json!("browser_bookmarks")));
    assert_eq!(results[0]["ok"], false);
    assert!(
        text(&results[0]).starts_with("There is no tool named 'read_web_page'. Available: "),
        "{}",
        text(&results[0])
    );
    assert_no_requests(&listener);
    assert_eq!(
        text(&results[1]),
        "KDE Connect is not installed (kdeconnect-cli is missing)"
    );
}
