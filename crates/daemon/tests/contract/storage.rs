//! Storage routes against an isolated daemon: status, destination checks,
//! background moves of large downloads with rollback, library reader
//! repointing, and feature stores moved before the next start.
//!
//! Every path lives in the test's temporary root. A fake `systemctl` handles
//! the helper stop and restart test. Moves stay on one filesystem, exercising the
//! rename path; `moving.rs` unit tests cover cross-volume copies.
use super::*;

fn launch(root: TempDir, config: Value) -> Daemon {
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    Daemon::start(root)
}
fn settled(d: &Daemon, kind: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = d.get(&format!("/storage?kind={kind}"));
        if status["move"]["state"] != "moving" {
            return status;
        }
        assert!(Instant::now() < deadline, "move did not finish");
        thread::sleep(Duration::from_millis(20));
    }
}
fn saved(d: &Daemon) -> Value {
    serde_json::from_slice(&fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap())
        .unwrap()
}

#[test]
fn status_and_destination_checks() {
    let d = launch(make_root(), json!({}));
    let data = d.root.path().join("data/happy-bot");
    let status = d.get("/storage");
    assert_eq!(status["folder"], "");
    assert_eq!(status["default_folder"], data.to_str().unwrap());
    assert_eq!(status["move"]["state"], "idle");
    let models = d.get("/storage?kind=models");
    assert_eq!(
        models["paths"][0],
        data.join("features/local-chat").to_str().unwrap()
    );
    assert_eq!(d.get("/storage?kind=settings")["readonly"], true);
    assert_eq!(
        d.post("/storage", json!({"kind":"bogus","folder":""}), 400)["code"],
        "invalid"
    );
    let relative = d.post("/storage/check", json!({"folder":"relative/dir"}), 200);
    assert_eq!(relative["ok"], false);
    let private = d.post(
        "/storage/check",
        json!({"folder":data.join("inside").to_str().unwrap()}),
        200,
    );
    assert_eq!(private["ok"], false, "{private}");
    assert!(private["problem"].as_str().unwrap().contains("private"));
    let elsewhere = d.root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let good = d.post(
        "/storage/check",
        json!({"folder":elsewhere.join("new").to_str().unwrap()}),
        200,
    );
    assert_eq!(good["ok"], true, "{good}");
    assert_eq!(
        good["folder"],
        elsewhere
            .canonicalize()
            .unwrap()
            .join("new")
            .to_str()
            .unwrap()
    );
    assert_eq!(
        d.post(
            "/storage",
            json!({"kind":"settings","folder":elsewhere.to_str().unwrap()}),
            403
        )["ok"],
        false
    );
}

#[test]
fn models_move_and_failed_move_rolls_back() {
    let root = make_root();
    let chat = root
        .path()
        .join("data/happy-bot/features/local-chat/models");
    fs::create_dir_all(&chat).unwrap();
    fs::write(chat.join("blob"), b"weights").unwrap();
    let d = launch(root, json!({}));
    let taken = d.root.path().join("taken");
    fs::create_dir_all(taken.join("local-chat")).unwrap();
    let started = d.post(
        "/storage",
        json!({"kind":"models","folder":taken.to_str().unwrap()}),
        200,
    );
    assert_eq!(started["move"]["state"], "moving", "{started}");
    let failed = settled(&d, "models");
    assert_eq!(failed["move"]["state"], "failed", "{failed}");
    assert!(chat.join("blob").is_file(), "original kept");
    assert!(
        saved(&d)
            .get("storage")
            .is_none_or(|s| s.get("models").is_none())
    );

    let target = d.root.path().join("fast");
    d.post(
        "/storage",
        json!({"kind":"models","folder":target.to_str().unwrap()}),
        200,
    );
    let done = settled(&d, "models");
    assert_eq!(done["move"]["state"], "done", "{done}");
    assert!(
        done["move"]["message"]
            .as_str()
            .unwrap()
            .contains("was moved")
    );
    let real = target.canonicalize().unwrap();
    assert_eq!(
        fs::read(real.join("local-chat/models/blob")).unwrap(),
        b"weights"
    );
    assert!(!chat.exists());
    assert_eq!(saved(&d)["storage"]["models"], real.to_str().unwrap());
    assert_eq!(done["folder"], real.to_str().unwrap());
    assert_eq!(done["used_bytes"], 7);
}

#[test]
fn archives_move_repoints_the_library_reader() {
    let root = make_root();
    let library = root.path().join("data/happy-bot/library");
    fs::create_dir_all(&library).unwrap();
    fs::write(library.join("wiki.zim"), b"zim").unwrap();
    fs::write(library.join("notes.txt"), b"not an archive").unwrap();
    let old = library.to_str().unwrap().to_owned();
    let config = json!({
        "library":{"folders":[old],"server":"library"},
        "tool_servers":{"library":{"command":"uvx","args":[
            "--with","dep-a","--with","dep-b","openzim-mcp","--mode","advanced",old,old
        ]}},
    });
    let d = launch(root, config);
    let target = d.root.path().join("books");
    d.post(
        "/storage",
        json!({"kind":"archives","folder":target.to_str().unwrap()}),
        200,
    );
    let done = settled(&d, "archives");
    assert_eq!(done["move"]["state"], "done", "{done}");
    let new = target.canonicalize().unwrap().join("library");
    assert!(new.join("wiki.zim").is_file());
    assert!(
        library.join("notes.txt").is_file(),
        "only archives move from the library"
    );
    let config = saved(&d);
    assert_eq!(config["library"]["folders"], json!([new]));
    assert_eq!(
        config["tool_servers"]["library"]["args"],
        json!([
            "--with",
            "dep-a",
            "--with",
            "dep-b",
            "openzim-mcp",
            "--mode",
            "advanced",
            new,
            new
        ])
    );
    assert_eq!(done["library"], new.to_str().unwrap());
}

#[test]
fn feature_stores_move_before_the_next_start() {
    let root = make_root();
    let voices = root.path().join("data/happy-bot/voices");
    fs::create_dir_all(&voices).unwrap();
    fs::write(voices.join("en.onnx"), b"voice").unwrap();
    let mut d = launch(root, json!({}));
    let drive = d.root.path().join("drive");
    fs::create_dir(&drive).unwrap();
    let real = drive.canonicalize().unwrap();
    let uid = nix::unistd::getuid();
    let leaf = |kind: &str, name: &str| real.join(format!("HappyBotData-{uid}/{kind}/{name}"));

    // A store that does not exist yet is created at the destination at once.
    let fresh = d.post(
        "/storage",
        json!({"kind":"history","folder":drive.to_str().unwrap()}),
        200,
    );
    assert_eq!(fresh["move"]["state"], "done", "{fresh}");
    let history = d.root.path().join("data/happy-bot/conversations");
    assert_eq!(
        fs::read_link(&history).unwrap(),
        leaf("history", "conversations")
    );
    assert_eq!(
        d.get("/storage?kind=history")["folder"],
        real.to_str().unwrap()
    );

    // Existing data waits for the next start.
    d.post(
        "/storage",
        json!({"kind":"voices","folder":drive.to_str().unwrap()}),
        200,
    );
    let pending = d.get("/storage?kind=voices");
    assert_eq!(pending["scheduled"], real.to_str().unwrap(), "{pending}");
    assert_eq!(pending["on_startup"], true);
    assert!(voices.is_dir() && !voices.is_symlink());
    d.stop();
    let next = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    let after = next.get("/storage?kind=voices");
    assert_eq!(after["folder"], real.to_str().unwrap(), "{after}");
    assert!(after["scheduled"].is_null());
    assert_eq!(fs::read_link(&voices).unwrap(), leaf("voices", "voices"));
    assert_eq!(
        fs::read(leaf("voices", "voices").join("en.onnx")).unwrap(),
        b"voice"
    );
    // Conversations still open through the trusted link.
    assert_eq!(next.get("/conversations")["ok"], true);
}

#[test]
fn concurrent_feature_choices_survive_restart() {
    let mut d = launch(make_root(), json!({}));
    let drive = d.root.path().join("drive");
    fs::create_dir(&drive).unwrap();
    let choices = ["history", "voices", "search", "speech"];
    let barrier = std::sync::Barrier::new(choices.len());
    thread::scope(|scope| {
        let (d, drive, barrier) = (&d, &drive, &barrier);
        for kind in &choices {
            scope.spawn(move || {
                barrier.wait();
                d.post("/storage", json!({"kind":kind,"folder":drive}), 200);
            });
        }
    });
    d.stop();
    let next = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    for kind in choices {
        assert_eq!(
            next.get(&format!("/storage?kind={kind}"))["folder"],
            json!(drive)
        );
    }
    assert_eq!(next.get("/conversations")["ok"], true);
}

#[test]
fn bad_records_and_partial_initialization_leave_existing_choices_intact() {
    let mut d = launch(make_root(), json!({}));
    let drive = d.root.path().join("drive");
    d.post("/storage", json!({"kind":"history","folder":drive}), 200);
    let state = d
        .root
        .path()
        .join("config/happy-bot/feature-locations.json");
    let original = fs::read(&state).unwrap();
    for bad in [r#"{"history":"bad"}"#, "{", "[]"] {
        fs::write(&state, bad).unwrap();
        d.post("/storage", json!({"kind":"voices","folder":drive}), 422);
        assert_eq!(fs::read_to_string(&state).unwrap(), bad);
        assert!(!d.root.path().join("data/happy-bot/voices").is_symlink());
    }
    fs::write(&state, &original).unwrap();
    let folder = drive.join(format!("HappyBotData-{}/speech", nix::unistd::getuid()));
    fs::create_dir(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir(folder.join("wake")).unwrap();
    d.post("/storage", json!({"kind":"speech","folder":drive}), 400);
    assert!(!folder.join("whisper").exists());
    assert!(folder.join("wake").is_dir());
    let alias = d.root.path().join("data/happy-bot/features/whisper");
    assert!(!alias.is_symlink());
    assert_eq!(fs::read(&state).unwrap(), original);
    fs::remove_dir(folder.join("wake")).unwrap();
    fs::create_dir(&alias).unwrap();
    fs::write(alias.join("keep"), "unmoved").unwrap();
    d.stop();
    let next = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    assert!(!alias.is_symlink());
    assert_eq!(next.get("/conversations")["ok"], true);
    assert!(next.get("/storage?kind=speech")["scheduled"].is_null());
}

#[test]
fn moved_history_has_a_private_readable_root_and_keeps_child_modes() {
    let root = make_root();
    let history = root.path().join("data/happy-bot/conversations");
    fs::create_dir_all(&history).unwrap();
    fs::set_permissions(&history, fs::Permissions::from_mode(0o755)).unwrap();
    let child = history.join("notes.txt");
    fs::write(&child, "kept").unwrap();
    fs::set_permissions(&child, fs::Permissions::from_mode(0o640)).unwrap();
    let mut d = launch(root, json!({}));
    let drive = d.root.path().join("drive");
    d.post("/storage", json!({"kind":"history","folder":drive}), 200);
    d.stop();
    let next = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    assert_eq!(next.get("/storage?kind=history")["folder"], json!(drive));
    assert!(history.is_symlink());
    assert_eq!(
        history.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        child.metadata().unwrap().permissions().mode() & 0o777,
        0o640
    );
    assert_eq!(fs::read_to_string(child).unwrap(), "kept");
    assert_eq!(next.get("/conversations")["ok"], true);
}

#[test]
fn second_helper_stop_failure_resumes_the_first_and_reports_restart_failure() {
    for restart_status in [0, 1] {
        let root = make_root();
        let envs = root.path().join("data/happy-bot/features/environments");
        fs::create_dir_all(&envs).unwrap();
        let units = root.path().join("config/systemd/user");
        fs::create_dir_all(&units).unwrap();
        for name in ["radicale", "searxng"] {
            fs::write(
                units.join(format!("happy-bot-{name}.service")),
                "[Unit]\nX-HappyBot=yes\nX-HappyBotRust=yes\n",
            )
            .unwrap();
        }
        super::turns::utility(
            &root,
            "systemctl",
            &format!(
                r#"
echo "$*" >> "$XDG_CONFIG_HOME/log"
case "$*" in
    *"is-active "*) echo active ;;
    *"stop happy-bot-searxng.service") exit 1 ;;
    *"start happy-bot-radicale.service") exit {restart_status} ;;
esac"#
            ),
        );
        let mut d = launch(root, json!({}));
        let drive = d.root.path().join("drive");
        d.post("/storage", json!({"kind":"software","folder":drive}), 200);
        d.stop();
        let next = Daemon::start(std::mem::replace(&mut d.root, make_root()));
        let status = next.get("/storage?kind=software");
        let error = status["error"].as_str().unwrap();
        assert!(
            error.contains("Could not stop happy-bot-searxng"),
            "{status}"
        );
        assert_eq!(
            error.contains("Could not restart happy-bot-radicale"),
            restart_status != 0
        );
        assert!(!envs.is_symlink());
        let commands = fs::read_to_string(next.root.path().join("config/log")).unwrap();
        assert!(commands.contains("stop happy-bot-radicale.service"));
        assert!(commands.contains("start happy-bot-radicale.service"));
    }
}

#[test]
fn existing_stores_keep_their_original_names_if_locations_cannot_be_committed() {
    use std::os::unix::fs::MetadataExt;
    let root = make_root();
    let speech = root.path().join("data/happy-bot/features");
    let config = root.path().join("config/happy-bot");
    let drive = root.path().join("drive");
    let dirs = [speech.join("whisper"), speech.join("wake")];
    for dir in &dirs {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("data"), "unmoved").unwrap();
    }
    let ids = dirs.each_ref().map(|d| d.metadata().unwrap().ino());
    let mut d = launch(root, json!({}));
    d.post("/storage", json!({"kind":"speech","folder":drive}), 200);
    d.stop();
    fs::set_permissions(&config, fs::Permissions::from_mode(0o500)).unwrap();
    let mut next = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    fs::set_permissions(&config, fs::Permissions::from_mode(0o700)).unwrap();
    for (dir, id) in dirs.iter().zip(ids) {
        assert!(!dir.is_symlink());
        assert_eq!(dir.metadata().unwrap().ino(), id);
        assert_eq!(fs::read_to_string(dir.join("data")).unwrap(), "unmoved");
    }
    next.stop();
    let again = Daemon::start(std::mem::replace(&mut next.root, make_root()));
    assert_eq!(again.get("/storage?kind=speech")["folder"], json!(drive));
    for dir in &dirs {
        assert!(dir.is_symlink());
        assert_eq!(fs::read_to_string(dir.join("data")).unwrap(), "unmoved");
    }
}
