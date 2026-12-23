//! The assistant uses a paired phone: what it may ask for, that a call reaches the phone
//! once, and that a switch on the phone or in the pairing is the last word.
//!
//! The model is scripted (`app_tools::turn`) and the phone is `FakePhone` on its own
//! thread, which takes calls from the link and answers with fixed replies. There is no KDE
//! Connect in these roots unless a test adds a fake program for it.
use super::{
    app_tools::{Step, script, start_with, turn},
    phone_fixture::*,
    *,
};
use sha2::{Digest, Sha256};
use std::{
    net::TcpListener,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const SILENT: &str = "unix:path=/nonexistent/no-bus";

/// A daemon with a scripted model, phone access and one paired phone.
fn ready(root: TempDir, permissions: Value) -> (Daemon, TcpListener, FakePhone) {
    fs::create_dir_all(root.path().join("home/Pictures")).unwrap();
    let bus = [("DBUS_SYSTEM_BUS_ADDRESS", SILENT.to_owned())];
    let (d, model) = start_with(root, &bus, json!({}));
    switch_on(&d);
    let phone = paired(&d, permissions);
    (d, model, phone)
}
/// Takes every call until it is dropped, and keeps what was asked.
struct Helper<'scope> {
    stop: &'scope AtomicBool,
    asked: Arc<Mutex<Vec<(String, Value)>>>,
}
impl<'scope> Helper<'scope> {
    fn start<'env>(
        scope: &'scope thread::Scope<'scope, 'env>,
        phone: &'env FakePhone,
        stop: &'scope AtomicBool,
        reply: impl Fn(&str, &Value) -> Value + Send + 'scope,
    ) -> Self {
        let asked = Arc::new(Mutex::new(vec![]));
        let list = asked.clone();
        scope.spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let waiting = phone.get("/v1/calls")["calls"].clone();
                for call in waiting.as_array().unwrap() {
                    let path = format!("/v1/calls/{}", call["id"].as_str().unwrap());
                    phone.post(&format!("{path}/begin"), json!({}));
                    // Nobody gets the same call twice.
                    let again = phone.call("POST", &format!("{path}/begin"), &json!({}));
                    assert_eq!(again.unwrap().0, 404);
                    let name = call["name"].as_str().unwrap();
                    list.lock()
                        .unwrap()
                        .push((name.into(), call["args"].clone()));
                    phone.post(&path, reply(name, &call["args"]));
                }
                thread::sleep(Duration::from_millis(30));
            }
        });
        Self { stop, asked }
    }
    fn asked(&self) -> Vec<(String, Value)> {
        self.asked.lock().unwrap().clone()
    }
}
impl Drop for Helper<'_> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
fn all_on(phone: &FakePhone) {
    let kinds = [
        "ring",
        "notify",
        "receive",
        "status",
        "notifications",
        "reply",
        "dial",
        "sms",
        "location",
        "photo",
        "alarm",
        "media",
        "quiet",
        "open",
        "contacts",
        "calendar",
    ];
    let tools: serde_json::Map<_, _> = kinds.iter().map(|k| ((*k).into(), true.into())).collect();
    let told = phone.post("/v1/tools", json!({"tools":tools}));
    assert_eq!(told["allowed"], true);
}
fn texts(results: &[Value]) -> Vec<&str> {
    results
        .iter()
        .map(|r| r["text"].as_str().unwrap())
        .collect()
}

#[test]
fn a_desktop_without_kde_connect_uses_the_app_on_the_phone() {
    let root = make_root();
    let report = root.path().join("home/Report.txt");
    fs::create_dir_all(report.parent().unwrap()).unwrap();
    fs::write(&report, "harbour").unwrap();
    let (d, model, phone) = ready(root, json!({}));
    let (results, offered) = turn(&d, &model, &[Step("phone_location", json!({}), None)]);
    assert!(!offered.contains(&json!("phone_location")));
    assert!(offered.contains(&json!("ring_phone")));
    assert_eq!(results[0]["ok"], false);

    all_on(&phone);
    let fetched = Mutex::new(vec![]);
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let helper = Helper::start(scope, &phone, &stop, |name, args| match name {
            "status" => json!({"ok":true,"battery":81,"charging":true,"connection":"Wi-Fi"}),
            "receive" if args["file"].is_object() => {
                let file = phone.post("/v1/downloads", json!({"id":args["file"]["id"]}));
                let path = format!("/v1/downloads/{}/bytes", file["id"].as_str().unwrap());
                *fetched.lock().unwrap() = phone.fetch(&path).2;
                json!({"ok":true,"note":"It is in Downloads."})
            }
            "notifications" => json!({"ok":true,"notices":[
                {"id":"n1","app":"Chat","title":"Ana","text":"Lunch?","can_reply":true}]}),
            "reply" => json!({"ok":true,"app":"Chat","title":"Ana"}),
            "photo" => {
                let bytes = b"a picture";
                let sum: String = Sha256::digest(bytes)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                phone.post(
                    "/v1/uploads",
                    json!({"id":"photo-1","name":"Photo.jpg","size":bytes.len(),"sha256":sum}),
                );
                phone.bytes("PUT", "/v1/uploads/photo-1?at=0", bytes, bytes.len());
                json!({"ok":true,"upload":"photo-1"})
            }
            "location" => json!({"ok":true,"latitude":46.5,"longitude":7.25,"accuracy":9}),
            "contacts" => {
                json!({"ok":true,"contacts":[{"name":"Ana","phones":["+1 555 0100"]}]})
            }
            _ => json!({"ok":true}),
        });
        let (results, offered) = turn(
            &d,
            &model,
            &[
                Step("list_phone_devices", json!({}), None),
                Step("ring_phone", json!({}), None),
                Step("send_to_device", json!({"file_or_url":report}), None),
                Step("phone_notifications", json!({"device":"test"}), None),
                Step(
                    "reply_to_phone_notification",
                    json!({"id":"n1","message":"Yes"}),
                    Some("allow"),
                ),
                Step("phone_location", json!({"reason":"For a walk"}), None),
                Step("take_phone_photo", json!({"reason":"The label"}), None),
                Step("find_contact", json!({"words":"ana"}), None),
                Step("set_phone_alarm", json!({"time":"25:00"}), None),
            ],
        );
        for name in ["phone_location", "dial_on_phone", "find_contact", "agenda"] {
            assert!(offered.contains(&json!(name)), "{name}");
        }
        assert!(!offered.contains(&json!("add_event")));
        let said = texts(&results);
        assert_eq!(
            said[0],
            "Test phone (Fixture 1): reachable, battery 81%, charging, on Wi-Fi"
        );
        assert_eq!(
            said[1],
            "Test phone is ringing until somebody presses Stop on it."
        );
        assert!(said[2].ends_with(" to Test phone. It is in Downloads."));
        assert_eq!(*fetched.lock().unwrap(), b"harbour");
        assert_eq!(said[3], "[n1] Chat: Ana: Lunch? (can reply)");
        assert_eq!(said[4], "Replied to Chat (Ana) through Test phone.");
        assert!(said[5].contains("latitude 46.50000, longitude 7.25000, within 9 m"));
        let photo = d.root.path().join("home/Pictures/Photo.jpg");
        assert!(said[6].contains(photo.to_str().unwrap()), "{}", said[6]);
        assert_eq!(fs::read(photo).unwrap(), b"a picture");
        // The phone that asked for it may fetch what was made, and so may the computer's chat.
        assert_eq!(results[6]["made"].as_array().map(Vec::len), Some(1));
        assert!(said[7].contains("+1 555 0100") && said[7].contains("Test phone"));
        assert!(said[8].contains("HH:MM"));
        let asked = helper.asked();
        let names: Vec<_> = asked.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(
            names,
            [
                "status",
                "ring",
                "receive",
                "notifications",
                "reply",
                "location",
                "photo",
                "contacts"
            ]
        );
        assert_eq!(asked[4].1, json!({"id":"n1","text":"Yes"}));
        assert_eq!(asked[5].1, json!({"why":"For a walk"}));
    });
}

#[test]
fn a_message_that_was_not_approved_never_reaches_the_phone() {
    let (d, model, phone) = ready(make_root(), json!({}));
    all_on(&phone);
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let helper = Helper::start(scope, &phone, &stop, |_, _| json!({"ok":true}));
        let sms = json!({"phone_number":"+1 555 0100","message":"Hi"});
        let (results, _) = turn(&d, &model, &[Step("send_sms", sms, Some("deny"))]);
        assert_eq!(results[0]["ok"], false);
        assert!(helper.asked().is_empty());
    });
}

#[test]
fn a_switch_on_the_phone_is_the_last_word() {
    let root = make_root();
    let log: PathBuf = root.path().join("kdc.log");
    script(
        root.path(),
        "kdeconnect-cli",
        r#"echo "$@" >>kdc.log
case "$*" in *--id-name-only) echo 'abcdef0123456789 Other phone';; esac"#,
    );
    let (d, model, phone) = ready(root, json!({}));
    phone.post(
        "/v1/tools",
        json!({"tools":{"ring":false,"location":true,"sms":false,"invented":true}}),
    );
    let stop = AtomicBool::new(false);
    thread::scope(|scope| {
        let helper = Helper::start(
            scope,
            &phone,
            &stop,
            |_, _| json!({"ok":false,"code":"declined","message":""}),
        );
        let (results, _) = turn(
            &d,
            &model,
            &[
                Step("ring_phone", json!({}), None),
                Step("phone_location", json!({}), None),
                // A device that only KDE Connect knows is still served by it.
                Step("ring_phone", json!({"device":"other"}), None),
                // Nobody is asked to approve what the phone will not do.
                Step(
                    "send_sms",
                    json!({"phone_number":"+1 555 0100","message":"Hi"}),
                    None,
                ),
            ],
        );
        let said = texts(&results);
        assert!(
            said[0].starts_with("This is switched off on Test phone."),
            "{}",
            said[0]
        );
        assert!(
            said[1].starts_with("Somebody said no to this on Test phone."),
            "{}",
            said[1]
        );
        assert_eq!(said[2], "Ringing Other phone.");
        assert!(
            said[3].starts_with("This is switched off on Test phone."),
            "{}",
            said[3]
        );
        assert_eq!(helper.asked().len(), 1);
    });
    let log = fs::read_to_string(log).unwrap();
    let rung: Vec<_> = log.lines().filter(|l| l.ends_with("--ring")).collect();
    assert_eq!(rung, ["--device abcdef0123456789 --ring"]);

    // Without the permission in the pairing the app is not asked at all.
    let id = d.get("/phones")["phones"][0]["id"].clone();
    d.post(
        "/phones/update",
        json!({"id":id,"permissions":{"tools":false}}),
        200,
    );
    let told = phone.post("/v1/tools", json!({"tools":{"ring":true}}));
    assert_eq!(told["allowed"], false);
    let refused = phone.call("POST", "/v1/calls/x/begin", &json!({})).unwrap();
    assert_eq!(refused.1["code"], "not_allowed");
    let (_, offered) = turn(&d, &model, &[]);
    assert!(!offered.contains(&json!("phone_location")));
}

#[test]
fn the_clipboard_goes_each_way_when_the_person_taps() {
    let root = make_root();
    let board = root.path().join("board");
    fs::write(&board, "from the computer\n").unwrap();
    script(root.path(), "wl-paste", "/usr/bin/cat board");
    script(root.path(), "wl-copy", "/usr/bin/cat >board");
    let extra = [
        ("DBUS_SYSTEM_BUS_ADDRESS", SILENT.to_owned()),
        ("WAYLAND_DISPLAY", "fixture".to_owned()),
    ];
    let (d, _model) = start_with(root, &extra, json!({}));
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let here = phone.get("/v1/clipboard");
    assert_eq!(here["text"].as_str().unwrap().trim(), "from the computer");
    let body = json!({"request_id":"clip-1","text":"from the phone"});
    phone.post("/v1/clipboard", body.clone());
    assert_eq!(fs::read_to_string(&board).unwrap(), "from the phone");
    // The history names the phone and holds neither text.
    let log = fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl")).unwrap();
    assert!(log.contains("clipboard_text") && log.contains("set_clipboard"));
    for text in ["from the computer", "from the phone"] {
        assert!(!log.contains(text), "{log}");
    }

    let id = d.get("/phones")["phones"][0]["id"].clone();
    let less = json!({"chat":false,"approve":false,"danger":false});
    d.post("/phones/update", json!({"id":id,"permissions":less}), 200);
    for method in ["GET", "POST"] {
        let refused = phone.call(method, "/v1/clipboard", &body).unwrap();
        assert_eq!(refused.1["code"], "not_allowed");
    }
}
