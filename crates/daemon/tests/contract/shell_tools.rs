//! Shell and service tools driven through real assistant turns with a scripted model.
//!
//! The daemon runs with the "changes" approval policy so the three risk
//! classes are visible: a read-only command runs without asking, a command
//! that changes something asks, a deletion asks as `danger` and can be
//! declined, and a password command is refused before any approval. Commands
//! really run inside bubblewrap on files in the test root; the terminal is a
//! fake `konsole` that runs the window's script directly, and `systemctl` is a
//! fake that records its arguments, so no user service manager is contacted.
//! Requires bubblewrap and user namespaces, like the index integration tests.
use super::turns::{answer, ask, launch, mock, request, tool, utility};
use super::*;

fn call(server: &std::net::TcpListener, name: &str, args: Value) {
    let (mut peer, _) = request(server);
    tool(&mut peer, name, args);
}
fn result(stream: &mut impl Iterator<Item = Value>) -> Value {
    stream.find(|e| e["type"] == "tool_result").unwrap()
}

#[test]
fn missing_terminal_recorder_is_reported_before_approval() {
    let (server, root, mut config) = mock();
    config["approval_policy"] = json!("changes");
    config["agent"] = json!({"terminal":"konsole"});
    symlink("/usr/bin/bash", root.path().join("bin/bash")).unwrap();
    let d = launch(root, config);
    let mut stream = ask(&d, json!({"message":"Make a marker in the terminal"}));
    call(
        &server,
        "run_in_terminal",
        json!({"command":"touch marker.txt","working_directory":d.root.path()}),
    );
    let event = stream
        .find(|e| {
            matches!(
                e["type"].as_str(),
                Some("approval_required" | "tool_result")
            )
        })
        .unwrap();
    assert_eq!(event["type"], "tool_result", "{event}");
    assert_eq!(event["ok"], false);
    assert!(
        event["text"].as_str().unwrap().contains("script"),
        "{event}"
    );
    assert!(!d.root.path().join("marker.txt").exists());
    let (peer, _) = request(&server);
    answer(peer, "The recorder is unavailable.");
    stream.last();
}

#[test]
fn commands_are_classified_run_isolated_and_declinable() {
    let (server, root, mut config) = mock();
    config["approval_policy"] = json!("changes");
    config["agent"] = json!({"terminal":"konsole"});
    for program in ["bash", "script"] {
        assert!(
            Path::new(&format!("/usr/bin/{program}")).is_file(),
            "This test needs /usr/bin/{program} (Bash and util-linux script)."
        );
        std::os::unix::fs::symlink(
            format!("/usr/bin/{program}"),
            root.path().join("bin").join(program),
        )
        .unwrap();
    }
    fs::remove_file(root.path().join("bin/konsole")).unwrap();
    utility(
        &root,
        "konsole",
        r#"while [ "$1" != -e ]; do shift; done; shift; exec "$@" </dev/null"#,
    );
    let work = root.path().join("home/Documents");
    fs::create_dir_all(&work).unwrap();
    let crew = work.join("crew-list.txt");
    fs::write(&crew, "Ada\nGrace\nKaren\n").unwrap();
    let d = launch(root, config);
    let private = d.root.path().join("data/happy-bot/secret.txt");
    fs::write(&private, "hidden").unwrap();

    let mut stream = ask(
        &d,
        json!({"message":"How many lines does crew-list.txt have?"}),
    );
    call(
        &server,
        "run_command",
        json!({"command":format!("wc -l {}", crew.display()),"working_directory":work}),
    );
    let counted = result(&mut stream);
    assert_eq!(counted["ok"], true, "{counted}");
    assert!(
        counted["text"]
            .as_str()
            .unwrap()
            .starts_with("[exit status 0]\n3 "),
        "{counted}"
    );
    call(
        &server,
        "run_command",
        json!({"command":"cat ../../data/happy-bot/secret.txt","working_directory":work}),
    );
    let hidden = result(&mut stream);
    assert_eq!(hidden["ok"], false, "{hidden}");
    assert!(!hidden["text"].as_str().unwrap().contains("hidden"));
    let (peer, _) = request(&server);
    answer(peer, "It has 3 lines.");
    assert!(stream.all(|e| e["type"] != "approval_required"));

    let mut stream = ask(&d, json!({"message":"Delete the crew list"}));
    call(
        &server,
        "run_command",
        json!({"command":"rm crew-list.txt","working_directory":work}),
    );
    let card = stream.find(|e| e["type"] == "approval_required").unwrap();
    assert_eq!(card["risk"], "danger");
    assert!(
        card["detail"]
            .as_str()
            .unwrap()
            .starts_with("deletes files")
    );
    d.post("/approve", json!({"id":card["id"],"decision":"deny"}), 200);
    assert_eq!(stream.last().unwrap()["stop"], "answered");
    assert!(crew.is_file());

    let mut stream = ask(&d, json!({"message":"Make a marker and install vim"}));
    call(
        &server,
        "run_command",
        json!({"command":"echo made > marker.txt","working_directory":work}),
    );
    let card = stream.find(|e| e["type"] == "approval_required").unwrap();
    assert_eq!(
        (card["risk"].as_str(), card["can_remember"].as_bool()),
        (Some("change"), Some(true))
    );
    d.post("/approve", json!({"id":card["id"],"decision":"allow"}), 200);
    assert_eq!(result(&mut stream)["ok"], true);
    assert_eq!(
        fs::read_to_string(work.join("marker.txt")).unwrap(),
        "made\n"
    );
    call(
        &server,
        "run_command",
        json!({"command":"sudo pacman -S vim"}),
    );
    let refused = result(&mut stream);
    assert!(
        refused["text"].as_str().unwrap().starts_with("Not run:"),
        "{refused}"
    );
    assert_eq!(refused["ok"], false);
    call(
        &server,
        "run_in_terminal",
        json!({"command":"touch t.txt; echo from-terminal","working_directory":work}),
    );
    let card = stream.find(|e| e["type"] == "approval_required").unwrap();
    assert_eq!(card["tool"], "run_in_terminal");
    d.post("/approve", json!({"id":card["id"],"decision":"allow"}), 200);
    let shown = result(&mut stream);
    assert_eq!(shown["ok"], true, "{shown}");
    assert!(
        shown["text"]
            .as_str()
            .unwrap()
            .starts_with("[finished with exit status 0]"),
        "{shown}"
    );
    assert!(
        shown["text"].as_str().unwrap().contains("from-terminal"),
        "{shown}"
    );
    let (peer, _) = request(&server);
    answer(peer, "Done.");
    stream.last();
    let runtime = d.root.path().join("runtime/happy-bot");
    assert!(
        !fs::read_dir(runtime)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("terminal-"))
    );
}

#[test]
fn user_services_and_journal_use_only_the_users_manager() {
    let (server, root, config) = mock();
    let log = root.path().join("systemctl.log");
    utility(
        &root,
        "systemctl",
        &format!(
            r#"echo "$*" >> "{}"
case "$*" in
  *list-units*) printf 'backup.service loaded active running Backup\nsync.service loaded failed failed Sync\n' ;;
  *list-timers*) printf '[{{"unit":"backup.timer","activates":"backup.service","next":0}}]' ;;
esac"#,
            log.display()
        ),
    );
    utility(
        &root,
        "journalctl",
        r#"case "$*" in *--user-unit*) echo "user line";; *) echo "-- No entries --";; esac"#,
    );
    let d = launch(root, config);
    let mut stream = ask(
        &d,
        json!({"message":"Which services failed, and why did sync fail?"}),
    );
    call(&server, "user_services", json!({}));
    let listed = result(&mut stream);
    assert_eq!(
        listed["text"],
        "Running: backup.service\nFailed: sync.service loaded failed failed Sync\nTimers:\nbackup.timer starts backup.service, no run scheduled"
    );
    call(&server, "read_journal", json!({"unit":"sync.service"}));
    assert_eq!(result(&mut stream)["text"], "user line");
    call(
        &server,
        "user_service_action",
        json!({"unit":"sync.service; rm -rf ~","action":"restart"}),
    );
    assert_eq!(result(&mut stream)["ok"], false);
    call(
        &server,
        "user_service_action",
        json!({"unit":"sync.service","action":"restart"}),
    );
    assert_eq!(result(&mut stream)["text"], "Restarted sync.service.");
    let (peer, _) = request(&server);
    answer(peer, "Restarted.");
    stream.last();
    let calls = fs::read_to_string(log).unwrap();
    assert!(calls.lines().all(|l| l.starts_with("--user ")), "{calls}");
    assert!(calls.contains("--user restart sync.service") && !calls.contains("rm -rf"));
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("/usr/bin/git")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn repositories_processes_containers_and_the_editor() {
    let (server, root, config) = mock();
    for program in ["git", "ps"] {
        std::os::unix::fs::symlink(
            format!("/usr/bin/{program}"),
            root.path().join("bin").join(program),
        )
        .unwrap();
    }
    let opened = root.path().join("opened");
    utility(
        &root,
        "kate",
        &format!(r#"echo "$*" > "{}""#, opened.display()),
    );
    utility(
        &root,
        "docker",
        r#"case "$1" in ps) printf 'harbour-db\tUp 2 hours\tpostgres:16\n';; logs) echo "ready to accept connections";; esac"#,
    );
    let repo = root.path().join("home/repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("notes.txt"), "alpha\nbeta\n").unwrap();
    git(&repo, &["add", "notes.txt"]);
    git(&repo, &["commit", "-q", "-m", "Add notes"]);
    fs::write(repo.join("notes.txt"), "alpha\ngamma\n").unwrap();
    fs::write(repo.join("draft.md"), "new").unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut child = std::process::Command::new("/usr/bin/sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let d = launch(root, config);
    let mut stream = ask(
        &d,
        json!({"message":"What changed, and stop that sleeper","workspace":repo}),
    );
    call(&server, "git_summary", json!({}));
    let summary = result(&mut stream)["text"].as_str().unwrap().to_owned();
    assert!(summary.starts_with("Branch: main\nStaged: none\nUnstaged: 1\n  modified notes.txt\nUntracked: 1\n  draft.md"), "{summary}");
    assert!(summary.contains("Add notes"), "{summary}");
    call(&server, "git_diff", json!({"scope":"both"}));
    let patch = result(&mut stream)["text"].as_str().unwrap().to_owned();
    assert!(
        patch.contains("No staged changes to tracked files.") && patch.contains("-beta\n+gamma"),
        "{patch}"
    );
    call(&server, "processes", json!({"sort":"memory","limit":3}));
    assert_eq!(
        result(&mut stream)["text"]
            .as_str()
            .unwrap()
            .lines()
            .count(),
        4
    );
    call(&server, "containers", json!({}));
    assert_eq!(
        result(&mut stream)["text"],
        "harbour-db\tUp 2 hours\tpostgres:16"
    );
    call(
        &server,
        "containers",
        json!({"logs_of":"harbour-db; rm -rf ~"}),
    );
    assert_eq!(result(&mut stream)["ok"], false);
    call(
        &server,
        "network_check",
        json!({"host":"127.0.0.1","port":port.local_addr().unwrap().port()}),
    );
    let net = result(&mut stream)["text"].as_str().unwrap().to_owned();
    assert!(
        net.starts_with("DNS: 127.0.0.1 is 127.0.0.1") && net.contains(": open ("),
        "{net}"
    );
    call(
        &server,
        "open_in_editor",
        json!({"path":"notes.txt","line":2}),
    );
    assert_eq!(
        result(&mut stream)["text"],
        format!("Opened {} at line 2.", repo.join("notes.txt").display())
    );
    call(
        &server,
        "stop_process",
        json!({"process":child.id().to_string()}),
    );
    let card = stream.find(|e| e["type"] == "approval_required").unwrap();
    assert_eq!(
        (card["risk"].as_str(), card["can_remember"].as_bool()),
        (Some("danger"), Some(false))
    );
    d.post("/approve", json!({"id":card["id"],"decision":"allow"}), 200);
    assert!(
        result(&mut stream)["text"]
            .as_str()
            .unwrap()
            .starts_with("Asked to stop: sleep (")
    );
    let (peer, _) = request(&server);
    answer(peer, "Done.");
    stream.last();
    assert!(!child.wait().unwrap().success());
    let deadline = Instant::now() + Duration::from_secs(2);
    while !opened.exists() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        fs::read_to_string(opened).unwrap().trim(),
        format!("--line 2 {}", repo.join("notes.txt").display())
    );
}
