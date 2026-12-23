//! Desktop context, Help screenshots, selection Fix, typing consent and
//! application menu routes against an isolated daemon.
//!
//! Each scenario runs the daemon on the private bus, mock KWin and portal
//! and fake programs of `desktop_session.rs`, at the harness's fixture bus
//! path and isolated PATH. Nothing touches the real session, clipboard,
//! screen or keyboard.
use super::*;
#[path = "desktop_session.rs"]
pub(super) mod session;
use session::*;

#[test]
fn context_reads_window_entry_clipboard_and_respects_privacy() {
    let root = make_root();
    programs(root.path());
    let bus = desktop(root.path());
    let d = start(root, json!({}), true);
    let app = d.get("/context/app");
    assert_eq!(
        app,
        json!({"ok":true,"app":"Kate","class":"org.kde.kate","title":"notes.txt — Kate","icon":"kate","window":"{w1}","screenshots":false})
    );
    let context = d.get("/context?kind=combined")["context"].clone();
    assert_eq!(context["schema"], "happy_bot_context.v1");
    assert_eq!(context["active_window"]["window"]["id"], "{w1}");
    assert_eq!(
        context["clipboard"],
        json!({"available":true,"source":"wl-paste","text":"old clip","error":""})
    );
    assert_eq!(context["session"]["user"], "test-user");
    let only = d.get("/context?kind=clipboard")["context"].clone();
    assert_eq!(only["active_window"], json!({"available":false}));
    // Every bridge script was private and removed after use.
    assert!(!bus.record.lock().unwrap().scripts.is_empty());
    let runtime = d.root.path().join("runtime/happy-bot");
    assert!(
        fs::read_dir(&runtime)
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().ends_with(".js"))
    );
    change_settings(&d, |s| s["agent"]["app_context"] = "off".into());
    assert_eq!(
        d.get("/context/app"),
        json!({"ok":true,"app":"","class":"","title":"","icon":"","window":""})
    );
    assert_eq!(
        d.post(
            "/context/screenshot",
            json!({"window":"{w1}","preview":true}),
            200
        ),
        json!({"ok":true,"taken":false,"reason":"disabled"})
    );
    assert_eq!(
        d.post(
            "/context/screenshot/edit",
            json!({"id":"0".repeat(32),"action":"point"}),
            403
        )["code"],
        "disabled"
    );
    assert_eq!(read_log(d.root.path(), "spectacle"), "");
}

#[test]
fn without_kwin_or_portal_context_is_empty_and_typing_is_declined() {
    let root = make_root();
    programs(root.path());
    let d = start(root, json!({}), false);
    assert_eq!(d.get("/context/app")["window"], "");
    let context = d.get("/context")["context"].clone();
    assert_eq!(context["active_window"]["available"], false);
    assert_eq!(context["clipboard"]["source"], "klipper");
    assert_eq!(d.get("/typing"), json!({"ok":true,"allowed":false}));
    assert_eq!(d.post("/typing/allow", json!({}), 409)["code"], "declined");
    let refused = d.post(
        "/selection/replace",
        json!({"window":"{w1}","text":"x"}),
        400,
    );
    assert!(
        refused["error"].as_str().unwrap().contains("closed"),
        "{refused}"
    );
    assert_eq!(
        d.post("/open/browser-focus", json!({"scheme":"https"}), 200),
        json!({"ok":true,"focused":false})
    );
}

#[test]
fn help_screenshot_preview_edits_and_one_turn_image() {
    let (listener, root, mut config) = super::turns::mock();
    config["models"]["bot"]["vision"] = true.into();
    programs(root.path());
    let bus = desktop(root.path());
    let d = start(root, config, false);
    let shot = d.post(
        "/context/screenshot",
        json!({"window":"{w1}","preview":true}),
        200,
    );
    assert_eq!(shot["taken"], true, "{shot}");
    assert_eq!(
        (
            shot["models"].clone(),
            shot["text_models"].clone(),
            shot["vision_models"].clone()
        ),
        (json!(["bot"]), json!(["bot"]), json!(["bot"]))
    );
    assert_eq!(bus.record.lock().unwrap().active, "{w1}");
    let id = shot["id"].as_str().unwrap().to_owned();
    let file = d
        .root
        .path()
        .join(format!("runtime/happy-bot/screenshots/{id}.png"));
    assert_eq!(shot["url"], format!("file://{}", file.display()));
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(read_log(d.root.path(), "spectacle").starts_with("-b -n -a --no-shadow -o "));
    let crop = d.post(
        "/context/screenshot/edit",
        json!({"id":id,"action":"crop","coordinates":[0,0,0.5,0.5]}),
        200,
    );
    assert_ne!(crop["id"], id);
    let mark = d.post(
        "/context/screenshot/edit",
        json!({"id":crop["id"],"action":"point","coordinates":[0.5,0.5]}),
        200,
    );
    assert_eq!(mark["ok"], true);
    assert_eq!(
        d.post(
            "/context/screenshot/edit",
            json!({"id":id,"action":"crop","coordinates":[0.6,0,0.5,1]}),
            400
        )["error"],
        "Drag across the area you want to keep."
    );
    for bad in [json!("../../etc/passwd"), json!("f".repeat(32)), json!(7)] {
        assert_eq!(
            d.post(
                "/context/screenshot/edit",
                json!({"id":bad,"action":"point","coordinates":[0,0]}),
                404
            )["code"],
            "not_found"
        );
    }
    let desktop_shot = d.post(
        "/context/screenshot",
        json!({"window":"","desktop":true,"preview":true}),
        200,
    );
    assert_eq!(desktop_shot["taken"], true);
    assert!(read_log(d.root.path(), "spectacle").contains("-b -n -f -d 350 -o "));
    let full = d.post("/screenshot", json!({}), 200);
    assert!(
        full["path"]
            .as_str()
            .unwrap()
            .contains("/screenshots/desktop-context-"),
        "{full}"
    );
    // The chosen picture and the application note reach the next model request once.
    let events = super::turns::ask(
        &d,
        json!({"message":"How do I do this?","about_window":{"app":"Kate","class":"org.kde.kate","title":"notes.txt — Kate","window":"{w1}"},
        "full_context":true,"include_screenshot":true,"screenshot_id":mark["id"]}),
    );
    let (stream, body) = super::turns::request(&listener);
    let sent = body.to_string();
    assert!(sent.contains("data:image/png;base64,"), "{sent}");
    assert!(
        sent.contains(
            "they had the application Kate (window title: \\\"notes.txt — Kate\\\") open"
        ),
        "{sent}"
    );
    assert!(sent.contains("teh selected text"), "{sent}");
    super::turns::answer(stream, "Use the menu.");
    assert_eq!(events.last().unwrap()["stop"], "answered");
    fs::remove_file(d.root.path().join("bin/spectacle")).unwrap();
    assert_eq!(
        d.post(
            "/context/screenshot",
            json!({"window":"{w1}","preview":true}),
            200
        )["reason"],
        "missing_spectacle"
    );
}

#[test]
fn selection_fix_rewrites_and_pastes_only_with_consent() {
    let (listener, root, config) = super::turns::mock();
    programs(root.path());
    let bus = desktop(root.path());
    let d = start(root, config, false);
    assert_eq!(
        d.post("/app/show", json!({"action":"fix"}), 200)["ok"],
        true
    );
    assert_eq!(
        d.get("/selection"),
        json!({"ok":true,"text":"teh selected text","window":"{w1}","app":"Kate","title":"notes.txt — Kate","terminal":false})
    );
    let rewriting = {
        let addr = d.addr().to_owned();
        let token = d.token.clone();
        thread::spawn(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .proxy(None)
                .http_status_as_error(false)
                .build()
                .into();
            let mut r = agent
                .post(format!("http://{addr}/selection/rewrite"))
                .header("Authorization", format!("Bearer {token}"))
                .send(
                    json!({"text":" teh selected text\n","style":"fix","instruction":""})
                        .to_string(),
                )
                .unwrap();
            serde_json::from_str::<Value>(&r.body_mut().read_to_string().unwrap()).unwrap()
        })
    };
    let (stream, body) = super::turns::request(&listener);
    assert!(body.to_string().contains("Correct the spelling"), "{body}");
    assert_eq!(body["tools"], Value::Null);
    super::turns::answer(stream, "<think>easy</think>\"the selected text\"");
    assert_eq!(
        rewriting.join().unwrap(),
        json!({"ok":true,"text":" the selected text\n","model":"bot","replaces":true})
    );
    bus.record.lock().unwrap().decline = true;
    assert_eq!(
        d.post("/typing/allow", json!({}), 409)["error"],
        "You declined to let the assistant control the keyboard."
    );
    assert_eq!(d.get("/typing")["allowed"], false);
    let declined = d.post(
        "/selection/replace",
        json!({"window":"{w1}","text":"fixed"}),
        400,
    );
    assert!(
        declined["error"]
            .as_str()
            .unwrap()
            .starts_with("Happy Bot may not type into other apps yet"),
        "{declined}"
    );
    assert!(bus.record.lock().unwrap().keys.is_empty());
    bus.record.lock().unwrap().decline = false;
    assert_eq!(
        d.post("/typing/allow", json!({}), 200),
        json!({"ok":true,"allowed":true})
    );
    let token = d.root.path().join("config/happy-bot/keyboard-portal-token");
    assert_eq!(fs::read_to_string(&token).unwrap(), "granted-token");
    assert_eq!(
        fs::metadata(&token).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // The refused paste left the new text on the clipboard to paste by hand.
    assert_eq!(read_log(d.root.path(), "clipboard"), "fixed");
    fs::write(d.root.path().join("log/clipboard"), "old clip").unwrap();
    fs::write(d.root.path().join("log/wl-copy"), "").unwrap();
    let replaced = d.post(
        "/selection/replace",
        json!({"window":"{w1}","text":"fixed"}),
        200,
    );
    assert_eq!(
        replaced["message"],
        "Replaced the selected text in \"notes.txt — Kate\"."
    );
    assert_eq!(
        bus.record.lock().unwrap().keys,
        vec![(0xFFE3, 1), ('v' as i32, 1), ('v' as i32, 0), (0xFFE3, 0)]
    );
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(read_log(d.root.path(), "wl-copy"), "fixed\nold clip\n");
    let audit = fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl")).unwrap();
    assert!(
        audit.contains("replace_selection") && audit.contains("\\\"characters\\\":5"),
        "{audit}"
    );
    let terminal = d.post(
        "/selection/replace",
        json!({"window":"{t1}","text":"rm -rf"}),
        400,
    );
    assert!(terminal["error"].as_str().unwrap().contains("terminals"));
    let gone = d.post(
        "/selection/replace",
        json!({"window":"{gone}","text":"x"}),
        400,
    );
    assert_eq!(
        gone["error"],
        "The window the text came from is closed; copy it instead"
    );
    assert_eq!(
        d.post("/selection/replace", json!({"window":"","text":"x"}), 400)["error"],
        "Happy Bot does not know which window the text came from; copy it instead"
    );
    assert_eq!(bus.record.lock().unwrap().keys.len(), 4);
    assert!(bus.record.lock().unwrap().restore_tokens.is_empty());
}

#[test]
fn application_menu_project_lines_and_browser_focus() {
    let root = make_root();
    programs(root.path());
    let _bus = desktop(root.path());
    let entry = root.path().join("data/applications/test-app.desktop");
    fs::write(&entry, "[Desktop Entry]\nName=Test\nExec=true\n").unwrap();
    let d = start(root, json!({}), false);
    let path = entry.to_str().unwrap();
    let info = d.get(&format!("/quick/app?path={}", url_escape(path)));
    assert_eq!(
        info,
        json!({"ok":true,"package":"testpkg","source":"standard","update":"sudo pacman -Syu","uninstall":"sudo pacman -Rs testpkg","autostart":false})
    );
    d.post(
        "/quick/app",
        json!({"path":path,"action":"autostart_on"}),
        200,
    );
    let login = d.root.path().join("config/autostart/test-app.desktop");
    assert_eq!(
        fs::read_to_string(&login).unwrap(),
        fs::read_to_string(&entry).unwrap()
    );
    assert_eq!(
        d.get(&format!("/quick/app?path={}", url_escape(path)))["autostart"],
        true
    );
    assert_eq!(
        d.post(
            "/quick/app",
            json!({"path":path,"action":"autostart_off"}),
            200
        )["message"],
        "test-app no longer starts at login"
    );
    assert!(!login.exists());
    assert_eq!(
        d.post("/quick/app", json!({"path":path,"action":"uninstall"}), 200)["message"],
        "Opened a terminal: sudo pacman -Rs testpkg"
    );
    thread::sleep(Duration::from_millis(300));
    let konsole = read_log(d.root.path(), "konsole");
    assert!(
        konsole.starts_with("--separate\n-e\nbash\n-c\ncd "),
        "{konsole}"
    );
    assert_eq!(
        d.post("/quick/app", json!({"path":path,"action":"format"}), 400)["error"],
        "unknown action 'format'"
    );
    assert_eq!(
        d.post(
            "/quick/app",
            json!({"path":"/nope.desktop","action":"update"}),
            400
        )["code"],
        "invalid"
    );
    let audit = fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl")).unwrap();
    let row = audit
        .lines()
        .find(|l| l.contains("\"tool\":\"app_uninstall\""))
        .unwrap();
    assert!(row.contains("\"risk\":\"danger\""), "{audit}");
    let file = d.root.path().join("project.rs");
    fs::write(&file, "fn main() {}\n").unwrap();
    d.post("/project/open", json!({"path":file,"line":3}), 200);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(
        read_log(d.root.path(), "kate"),
        format!("--line\n3\n--\n{}\n", file.display())
    );
    assert_eq!(
        d.post("/project/open", json!({"path":file,"line":0}), 400)["code"],
        "open_failed"
    );
    assert_eq!(
        d.post("/project/open", json!({"path":"/missing","line":1}), 400)["error"],
        "The matched file is no longer available."
    );
    assert_eq!(
        d.post("/open/browser-focus", json!({"scheme":"https"}), 200),
        json!({"ok":true,"focused":true})
    );
    assert_eq!(
        d.post("/open/browser-focus", json!({"scheme":"file"}), 400)["code"],
        "invalid"
    );
}
fn url_escape(path: &str) -> String {
    path.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"/-_.".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
