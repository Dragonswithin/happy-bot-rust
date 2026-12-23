//! The promises the session daemon keeps on every system, checked from outside.
//!
//! Each scenario starts the real daemon with its own temporary home, talks to it
//! as the app does and ends it. Linux and Windows run the same scenarios. The
//! Linux desktop, tools and services are in `contract.rs`. The model is a small
//! server in the test itself; nothing leaves this computer. `session/harness.rs`
//! starts both. `session/tools.rs` holds the scenarios of the file tools,
//! `session/services.rs` those of mail, calendars, documents, lists and tool servers,
//! and four hold what only Windows does in its own way: `session/papers.rs` reads and
//! makes documents, pictures and sound, `session/computer.rs` looks after running
//! programs and the network, `session/desktop.rs` moves windows and changes the volume
//! and the displays, and `session/commands.rs` runs protected commands.
use happy_bot_platform::{SessionDir, disk};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    process::Stdio,
};

#[cfg(all(windows, feature = "commands"))]
#[path = "session/commands.rs"]
mod commands;
#[cfg(windows)]
#[path = "session/computer.rs"]
mod computer;
#[cfg(windows)]
#[path = "session/desktop.rs"]
mod desktop;
#[path = "session/harness.rs"]
mod harness;
#[cfg(windows)]
#[path = "session/papers.rs"]
mod papers;
#[path = "session/services.rs"]
mod services;
#[path = "session/tools.rs"]
mod tools;
use harness::{Daemon, Model, SECRET, daemon, folder, home};

#[test]
fn only_the_holder_of_the_token_is_served() {
    let d = Daemon::start(home(), &Value::Null);
    let ask = |host: &str, extra: &str| {
        let mut stream = TcpStream::connect(&d.address).unwrap();
        write!(
            stream,
            "GET /settings HTTP/1.1\r\nHost: {host}\r\n{extra}Connection: close\r\n\r\n"
        )
        .unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        reply.split(' ').nth(1).unwrap().to_owned()
    };
    let token = format!("Authorization: Bearer {}\r\n", d.token);
    assert_eq!(ask(&d.address, &token), "200");
    assert_eq!(ask(&d.address, ""), "401");
    assert_eq!(ask(&d.address, "Authorization: Bearer wrong\r\n"), "401");
    assert_eq!(ask("elsewhere", &token), "403");
    let page = format!("{token}Origin: http://{}\r\n", d.address);
    assert_eq!(ask(&d.address, &page), "403");
}

/// The daemon answers these before it has read them to the end.
#[test]
fn a_refused_large_request_still_gets_its_answer() {
    let d = Daemon::start(home(), &Value::Null);
    let send = |path: &str, token: &str, megabytes: usize| {
        let mut stream = TcpStream::connect(&d.address).unwrap();
        let body = vec![b' '; megabytes << 20];
        write!(
            stream,
            "POST {path} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            d.address,
            body.len()
        )
        .unwrap();
        stream.write_all(&body).expect("sent completely");
        let mut reply = String::new();
        stream.read_to_string(&mut reply).expect("an answer");
        reply
    };
    for _ in 0..5 {
        let reply = send("/ask", &d.token, 40);
        assert!(
            reply.contains(" 400 ") && reply.contains("too large"),
            "{reply}"
        );
        assert!(send("/ask", "wrong", 20).contains(" 401 "));
        assert!(send("/open", &d.token, 20).contains(" 400 "));
    }
}

#[test]
fn stored_files_are_private_and_end_with_the_session() {
    let (_model, config) = Model::new();
    let d = Daemon::start(home(), &config);
    let session = folder(d.root.path(), "Session");
    assert!(SessionDir::open(&session).unwrap().is_private().unwrap());
    let changed = d.send("POST", "/ui", &json!({"changes":{"robot_style":"nixie"}}));
    assert_eq!(changed.0, 200, "{}", changed.1);
    let settings = folder(d.root.path(), "Settings").join("config.json");
    for file in [
        session.join("token"),
        session.join("daemon.json"),
        settings.clone(),
    ] {
        let facts = disk::facts_at(&file).unwrap();
        assert!(facts.private && facts.mine, "{}", file.display());
    }
    // The key stays in the file. No client ever sees it.
    assert!(fs::read_to_string(&settings).unwrap().contains(SECRET));
    assert!(!d.get("/settings").to_string().contains(SECRET));
    let root = d.stop();
    assert!(!session.join("token").exists() && !session.join("daemon.json").exists());
    let d = Daemon::again(root);
    assert_eq!(d.get("/health")["ui"]["robot_style"], "nixie");
}

#[test]
fn one_session_has_one_daemon() {
    let d = Daemon::start(home(), &Value::Null);
    let second = daemon(d.root.path())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(!second.status.success());
    assert_eq!(d.get("/health")["pid"], d.child.id());
    // One that was ended by force does not keep the next from starting.
    let mut d = d;
    d.child.kill().unwrap();
    d.child.wait().unwrap();
    let root = std::mem::replace(&mut d.root, home());
    let next = Daemon::again(root);
    assert_eq!(next.get("/health")["status"], "idle");
}

#[test]
fn a_conversation_is_answered_and_kept() {
    let (model, config) = Model::new();
    let d = Daemon::start(home(), &config);
    let events = d.ask("Say hello, Ä 🦀");
    let asked = model.answer("Hello from the model");
    let events: Vec<_> = events.iter().collect();
    let last = asked["messages"].as_array().unwrap().last().unwrap();
    assert!(last["content"].to_string().contains("Say hello, Ä 🦀"));
    assert!(
        events
            .iter()
            .any(|e| e.to_string().contains("Hello from the model"))
    );
    assert!(!events.iter().any(|e| e["type"] == "error"), "{events:?}");
    // Nothing that would run unprotected is offered to a model. `commands.rs` checks
    // the two that a build with the protection may offer.
    if cfg!(windows) {
        let offered = asked["tools"].to_string();
        let mut absent = vec!["run_in_terminal", "open_terminal"];
        if cfg!(not(feature = "commands")) {
            absent.extend(["run_command", "git_diff"]);
        }
        for name in absent {
            assert!(!offered.contains(&format!("\"{name}\"")), "{name}");
        }
        assert!(offered.contains("\"calculate\""));
    }
    let root = d.stop();
    let d = Daemon::again(root);
    let saved = d.get("/conversations");
    let id = saved["conversations"][0]["id"].as_str().unwrap().to_owned();
    let text = d.get(&format!("/conversation?id={id}")).to_string();
    assert!(text.contains("Hello from the model"), "{text}");
    let gone = d.send("POST", "/conversations/delete", &json!({"id":id}));
    assert_eq!(gone.0, 200, "{}", gone.1);
    assert_eq!(d.get("/conversations")["conversations"], json!([]));
}

#[test]
fn private_places_are_never_searched_or_opened() {
    let root = home();
    let docs = root.path().join("Documents");
    fs::create_dir(&docs).unwrap();
    let letter = docs.join("Café tax 2026.txt");
    fs::write(&letter, "x").unwrap();
    let config = json!({"tool_servers":{"files":{"command":"happy-bot",
        "args":["file-index-serve","--index","folders"],"read_only":true}},
        "roles":{"file_search":{"server":"files","tool":"find_files"}}});
    let d = Daemon::start(root, &config);
    let found = |text: &str| {
        let reply = d.get(&format!("/search?q={text}"));
        let hits = reply["hits"]
            .as_array()
            .unwrap_or_else(|| panic!("{reply}"));
        hits.iter()
            .map(|hit| PathBuf::from(hit["location"].as_str().unwrap()))
            .collect::<Vec<_>>()
    };
    let same = |a: &Path| disk::identity(a) == disk::identity(&letter);
    assert!(found("tax%202026").iter().any(|hit| same(hit)));
    assert_eq!(found("config.json"), Vec::<PathBuf>::new());
    let open = |path: &Path| {
        let (status, reply) = d.send("POST", "/open", &json!({"location":path}));
        assert!(status >= 400, "{} {reply}", path.display());
        reply["code"].as_str().unwrap_or_default().to_owned()
    };
    // An allowed one gets further. Here Linux has no program to open it with;
    // Windows would open a window, which `tests/windows/app.py` checks.
    if !cfg!(windows) {
        assert_eq!(open(&letter), "unavailable");
    }
    let config = folder(d.root.path(), "Settings").join("config.json");
    let token = folder(d.root.path(), "Session").join("token");
    let mut private = vec![config.clone(), token.clone()];
    if cfg!(windows) {
        // The same file, spelled differently.
        private.push(config.to_str().unwrap().to_uppercase().into());
        private.push(config.to_str().unwrap().replace('\\', "/").into());
        private.push(format!(r"\\?\{}", token.display()).into());
        private.push(format!(r"{}::$DATA", token.display()).into());
        private.push(format!("{}.", config.display()).into());
    }
    let alias = docs.join("notes.json");
    fs::hard_link(&config, &alias).unwrap();
    private.push(alias);
    for path in private {
        assert_eq!(open(&path), "invalid", "{}", path.display());
    }
}

/// What is missing says so, instead of failing or pretending.
#[cfg(windows)]
#[test]
fn features_that_are_missing_say_so() {
    let d = Daemon::start(home(), &Value::Null);
    for (method, path) in [
        ("POST", "/screenshot"),
        ("POST", "/typing/allow"),
        ("POST", "/library/use"),
        ("POST", "/quick/app"),
        ("POST", "/searxng"),
        ("POST", "/storage"),
    ] {
        let (status, reply) = d.send(method, path, &json!({"folder":"C:\\","kind":"history"}));
        assert_eq!(status, 503, "{path} {reply}");
        assert_eq!(reply["code"], "unavailable", "{path}");
    }
    assert_eq!(d.get("/app")["running"], false);
    assert_eq!(d.get("/storage?kind=history")["readonly"], true);
}
