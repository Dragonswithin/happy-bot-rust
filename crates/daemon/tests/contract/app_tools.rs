//! Process-level tests of the application, software, places and web-page tools.
//!
//! Each test runs the real daemon with a scripted model (the loopback listener below) and
//! drives tools through ordinary assistant turns. Host programs are fake shell scripts in the
//! private `bin` folder (the daemon's whole `PATH`), and they only record their arguments in
//! the temporary root. Desktop entries, autostart entries, browser bookmarks and the menu
//! cache live under private HOME and XDG folders. Public services are a loopback fixture
//! server reached through the debug-only `HAPPY_BOT_TEST_PUBLIC_ORIGIN`; no test contacts
//! the internet, starts a real application, or changes the user's settings or packages.
//! `turn` is shared with `phone_tools.rs`.
use super::*;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
    sync::{Arc, Mutex},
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
    listener.set_nonblocking(true).unwrap();
    let start = Instant::now();
    let mut stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "no model request"
        );
        thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false).unwrap();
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

/// A loopback stand-in for Nominatim, the router, Open-Meteo and a public web page.
fn services(seen: Arc<Mutex<Vec<String>>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let target = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            let mut agent = String::new();
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap() == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_lowercase().strip_prefix("user-agent: ") {
                    agent = v.trim().to_owned();
                }
            }
            seen.lock().unwrap().push(format!("{target} {agent}"));
            let path = target.split('?').next().unwrap_or_default();
            let (kind, body) = if path == "/search" && target.contains("Zoo") {
                (
                    "application/json",
                    r#"[{"lat":"52.5","lon":"13.3","display_name":"Zoo, Berlin","type":"zoo"}]"#
                        .to_owned(),
                )
            } else if path == "/search" {
                ("application/json", r#"[{"lat":"52.52","lon":"13.40","display_name":"Town Hall, Berlin","type":"townhall"},{"display_name":"no coordinates"}]"#.to_owned())
            } else if path.starts_with("/routed-foot/") {
                (
                    "application/json",
                    r#"{"code":"Ok","routes":[{"distance":2500.0,"duration":1860.0}]}"#.to_owned(),
                )
            } else if path == "/v1/search" {
                ("application/json", r#"{"results":[{"name":"Paris","admin1":"Texas","country":"United States","country_code":"US","latitude":33.66,"longitude":-95.55},{"name":"Paris","admin1":"Île-de-France","country":"France","country_code":"FR","latitude":48.85,"longitude":2.35}]}"#.to_owned())
            } else if path == "/v1/forecast" {
                ("application/json", r#"{"current":{"temperature_2m":5.3,"apparent_temperature":2.0,"weather_code":3,"wind_speed_10m":11.2},"daily":{"time":["2026-12-18"],"temperature_2m_min":[1.5],"temperature_2m_max":[6.0],"precipitation_probability_max":[80],"weather_code":[61],"sunrise":["2026-12-18T08:40"],"sunset":["2026-12-18T16:56"]}}"#.to_owned())
            } else if path == "/page" {
                ("text/html; charset=utf-8", "<html><head><title>Fixture &amp; Page</title><script>x()</script></head><body><nav>menu</nav><p>Hello   world</p></body></html>".to_owned())
            } else if path == "/redirect" {
                let _ = write!(
                    stream,
                    "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.2:{port}/page\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            } else {
                let _ = write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                continue;
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    port
}

#[test]
fn places_weather_pages_and_bookmarks_respect_origins_and_local_only() {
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
    let seen = Arc::new(Mutex::new(Vec::new()));
    let port = services(seen.clone());
    let origin = format!("http://127.0.0.1:{port}");
    let (d, model) = start(root, &[("HAPPY_BOT_TEST_PUBLIC_ORIGIN", origin.clone())]);
    let (results, offered) = turn(
        &d,
        &model,
        &[
            Step("weather", json!({"place":"Paris, France","days":1}), None),
            Step("find_place", json!({"query":"Town Hall"}), None),
            Step(
                "directions",
                json!({"destination":"Zoo","start":"Town Hall","mode":"walk"}),
                None,
            ),
            Step(
                "read_web_page",
                json!({"url":format!("{origin}/page")}),
                None,
            ),
            Step(
                "read_web_page",
                json!({"url":format!("{origin}/redirect")}),
                None,
            ),
            Step("read_web_page", json!({"url":"http://127.0.0.1:9/"}), None),
            Step("browser_bookmarks", json!({"contains":"fixture"}), None),
        ],
    );
    assert!(offered.contains(&json!("weather")));
    assert_eq!(
        text(&results[0]),
        "Paris, Île-de-France, France: now 5.3°C (feels 2.0°C), overcast, wind 11.2 km/h\n\
         2026-12-18: 1.5–6.0°C, light rain, rain 80%, sunrise 08:40, sunset 16:56\n(Open-Meteo)"
    );
    assert_eq!(results[0]["card"]["kind"], "weather");
    assert_eq!(results[0]["card"]["days"][0]["high"], "6.0");
    assert_eq!(
        text(&results[1]),
        "- Town Hall, Berlin (townhall): https://www.openstreetmap.org/?mlat=52.52&mlon=13.40#map=16/52.52/13.40"
    );
    assert_eq!(
        text(&results[2]),
        "Walking from Town Hall, Berlin to Zoo, Berlin: 2.5 km (1.6 mi), about 31 min without traffic.\n\
         Route: https://www.openstreetmap.org/directions?engine=fossgis_osrm_foot&route=52.52%2C13.40%3B52.5%2C13.3"
    );
    assert_eq!(results[2]["card"]["mode"], "walk");
    assert_eq!(results[2]["card"]["start"], "Town Hall");
    assert_eq!(
        text(&results[3]),
        format!("Fixture & Page\n{origin}/page\n\nHello world")
    );
    assert_eq!(
        text(&results[4]),
        "the page could not be fetched: The resolved address is outside the allowed network."
    );
    assert_eq!(results[5]["ok"], false);
    assert_eq!(
        text(&results[6]),
        "Fixture Docs  https://docs.example/fixture  [Chromium]"
    );
    let seen = seen.lock().unwrap().clone();
    assert!(
        seen.iter()
            .any(|s| s.starts_with("/v1/forecast?") && s.ends_with(" happy-bot"))
    );
    assert!(
        seen.iter()
            .any(|s| s.starts_with("/search?q=Town+Hall&format=jsonv2&limit=5 happybot/1.0"))
    );
    // The redirect to another loopback address and the other port were never contacted.
    assert_eq!(seen.iter().filter(|s| s.starts_with("/page ")).count(), 1);
    assert!(seen.iter().any(|s| s == "/page mozilla/5.0 (happy bot)"));
}

#[test]
fn local_only_withholds_public_lookups() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let origin = format!("http://127.0.0.1:{}", services(seen.clone()));
    let (d, model) = start_with(
        make_root(),
        &[("HAPPY_BOT_TEST_PUBLIC_ORIGIN", origin.clone())],
        json!({"local_only":true}),
    );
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
    assert_eq!(text(&results[0]), "That tool is unavailable.");
    assert!(seen.lock().unwrap().is_empty());
    assert_eq!(
        text(&results[1]),
        "KDE Connect is not installed (kdeconnect-cli is missing)"
    );
}
