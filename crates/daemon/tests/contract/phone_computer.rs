//! The computer seen and controlled from a phone, from the outside: what needs which
//! right, what needs a signature for exactly one action, and what the history keeps.
//! Home Assistant is a fake on loopback and every program a fake on the test's own
//! `PATH`. No session or system bus can be reached, so nothing here acts on the desktop
//! of the person who runs it.
use super::{
    fakes::program,
    home::{TOKEN, fake_home},
    phone_fixture::*,
    turns::{answer, mock, request},
    *,
};

fn ready(config: Value, permissions: Value) -> (Daemon, FakePhone) {
    let root = make_root();
    let log = r#"echo "$*" >>"$(/usr/bin/dirname "$0")/pressed.log""#;
    program(root.path(), "loginctl", &format!("{log}\n"));
    program(root.path(), "systemctl", &format!("{log}\n"));
    program(root.path(), "gio", r#"/usr/bin/rm -- "$3""#);
    let d = phone_daemon_in(root, config);
    switch_on(&d);
    let phone = paired(&d, permissions);
    (d, phone)
}
fn pressed(d: &Daemon) -> String {
    fs::read_to_string(d.root.path().join("bin/pressed.log")).unwrap_or_default()
}
fn history(d: &Daemon) -> Vec<Value> {
    fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}
fn code(phone: &FakePhone, path: &str, body: &Value) -> String {
    let (_, reply) = phone.call("POST", path, body).unwrap();
    reply["code"].as_str().unwrap_or("allowed").to_owned()
}
/// The same call with the answer to its question.
fn signed(phone: &FakePhone, body: &Value, question: &Value) -> Value {
    let mut body = body.clone();
    body["challenge"] = question["challenge"].clone();
    body["signature"] = phone.confirm(question, "allow").into();
    body
}

#[test]
fn closing_everything_needs_the_right_and_a_fingerprint_for_that_button() {
    let (d, phone) = ready(json!({}), json!({}));
    phone.post("/v1/power", json!({"action":"lock"}));
    phone.post("/v1/power", json!({"action":"suspend"}));
    assert_eq!(pressed(&d), "lock-session\nsuspend\n");
    let restart = json!({"action":"restart"});
    assert_eq!(code(&phone, "/v1/power", &restart), "not_allowed");
    assert_eq!(
        code(&phone, "/v1/power", &json!({"action":"explode"})),
        "invalid"
    );
    let id = d.get("/phones")["phones"][0]["id"].clone();
    d.post(
        "/phones/update",
        json!({"id":id,"permissions":{"danger":true}}),
        200,
    );

    let asked = || phone.post("/v1/power", restart.clone())["confirm"].clone();
    let question = asked();
    assert!(
        question["summary"]
            .as_str()
            .unwrap()
            .starts_with("Restart ")
    );
    // Neither another button nor another key can use the answer, and it is gone after that.
    let other = signed(&phone, &json!({"action":"shutdown"}), &question);
    assert_eq!(code(&phone, "/v1/power", &other), "not_confirmed");
    let late = signed(&phone, &restart, &question);
    assert_eq!(code(&phone, "/v1/power", &late), "not_confirmed");
    let question = asked();
    let mut forged = signed(&phone, &restart, &question);
    forged["signature"] = FakePhone::new(1).confirm(&question, "allow").into();
    assert_eq!(code(&phone, "/v1/power", &forged), "not_confirmed");
    let question = asked();
    let mut unsigned = signed(&phone, &restart, &question);
    unsigned["signature"] = json!("");
    assert_eq!(code(&phone, "/v1/power", &unsigned), "not_confirmed");
    let before = history(&d).len();
    // The right answer gets as far as the desktop, which this test does not have.
    let question = asked();
    let right = signed(&phone, &restart, &question);
    assert_eq!(code(&phone, "/v1/power", &right), "unavailable");
    assert_eq!(code(&phone, "/v1/power", &right), "not_confirmed");
    let rows = history(&d);
    assert_eq!(rows.len(), before + 1);
    let last = rows.last().unwrap();
    assert_eq!(
        (&last["risk"], &last["phone"]),
        (&json!("danger"), &json!("Test phone"))
    );
}

#[test]
fn devices_at_home_are_pressed_one_at_a_time_and_locks_are_confirmed() {
    let ha = fake_home();
    let home = json!({"home":{"url":ha.url,"token":TOKEN}});
    let (d, phone) = ready(home, json!({"approve":true,"danger":true}));
    let all = phone.get("/v1/home");
    assert_eq!(all["set_up"], true);
    assert!(!all.to_string().contains(TOKEN));
    let devices = all["devices"].as_array().unwrap();
    let find = |id: &str| devices.iter().find(|t| t["id"] == id).unwrap();
    assert_eq!(find("light.ceiling")["room"], "Living Room");
    assert_eq!(find("lock.front")["danger"], true);
    assert_eq!(find("sensor.up_temp")["unit"], "°C");
    let service = |path: &str| ha.paths().iter().filter(|p| p.ends_with(path)).count();
    phone.post("/v1/home", json!({"id":"light.ceiling","action":"on"}));
    assert_eq!(service("/api/services/light/turn_on"), 1);
    // Words that could mean several devices are not an id.
    for id in ["lights", "all lights", ""] {
        assert_eq!(
            code(&phone, "/v1/home", &json!({"id":id,"action":"off"})),
            "invalid"
        );
    }
    let unlock = json!({"id":"lock.front","action":"unlock"});
    let question = phone.post("/v1/home", unlock.clone())["confirm"].clone();
    assert_eq!(question["summary"], "Front door: unlock");
    assert_eq!(service("/api/services/lock/unlock"), 0);
    phone.post("/v1/home", signed(&phone, &unlock, &question));
    assert_eq!(service("/api/services/lock/unlock"), 1);
    let rows = history(&d);
    assert_eq!(rows.last().unwrap()["risk"], "danger");
    assert!(rows.iter().all(|r| r["phone"] == "Test phone"));
}

#[test]
fn a_routine_run_from_a_phone_is_that_phones_question() {
    let (server, root, mut config) = mock();
    program(root.path(), "systemctl", "exit 0");
    config["routines"] = json!({"Harbour report":{"request":"Say how the harbour is"}});
    let d = phone_daemon_in(root, config);
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let list = phone.get("/v1/routines");
    assert_eq!(list["routines"][0]["when"], "only when asked");
    let because = "The phone started charging";
    let run = json!({"request_id":"routine-1","name":"Harbour report","because":because});
    let turn = phone.post("/v1/routines/run", run.clone());
    answer(request(&server).0, "The harbour is calm");
    let events = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
    let (_, last) = phone.stream(&events).last().unwrap();
    assert_eq!(last["type"], "done");
    // The request that is sent again finds the same turn.
    assert_eq!(phone.post("/v1/routines/run", run)["turn"], turn["turn"]);
    let ran: Vec<_> = history(&d)
        .into_iter()
        .filter(|r| r["tool"] == "run_routine")
        .collect();
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0]["phone"], "Test phone");
    assert!(ran[0].to_string().contains(because), "{}", ran[0]);

    let change = |id: &str, action: &str, more: Value| {
        let mut body = json!({"request_id":id,"action":action,"name":"Harbour report"});
        for (key, value) in more.as_object().unwrap() {
            body[key] = value.clone();
        }
        phone.call("POST", "/v1/routines", &body).unwrap().1
    };
    assert_eq!(
        change("change-1", "pause", json!({}))["routines"][0]["enabled"],
        false
    );
    assert_eq!(
        change("change-2", "save", json!({"request":"Something else"}))["code"],
        "conflict"
    );
    let kept = d.get("/settings")["settings"]["routines"]["Harbour report"].clone();
    assert_eq!(kept["request"], "Say how the harbour is");
    let saved = change(
        "change-3",
        "save",
        json!({"name":"Tide","request":"When is high tide?"}),
    );
    assert_eq!(saved["routines"].as_array().unwrap().len(), 2);
    assert_eq!(
        change("change-4", "delete", json!({}))["routines"][0]["name"],
        "Tide"
    );
    assert_eq!(change("change-5", "resume", json!({}))["code"], "not_found");
}

#[test]
fn what_was_done_is_listed_and_can_be_undone_once() {
    let (d, phone) = ready(json!({}), json!({}));
    let file = d.root.path().join("home/Downloads/From the phone.txt");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let id = d.get("/phones")["phones"][0]["id"].clone();
    let folders = json!({"id":id,"write_folders":[file.parent()]});
    d.post("/phones/update", folders, 200);
    let sum = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
    let upload = json!({"id":"file-1","name":"From the phone.txt","size":5,"sha256":sum});
    phone.post("/v1/uploads", upload);
    phone.bytes("PUT", "/v1/uploads/file-1?at=0", b"hello", 5);
    phone.post("/v1/uploads/file-1/save", json!({"folder":file.parent()}));
    assert!(file.exists());
    let seen = phone.get("/v1/history");
    assert_eq!(seen["actions"][0]["phone"], "Test phone");
    let change = seen["undo"][0].clone();
    assert_eq!(change["what"], "Saved From the phone.txt from Test phone");
    // Taking a file away asks for a fingerprint, which this phone may not give yet.
    let body = json!({"request_id":"undo-1","id":change["id"]});
    assert_eq!(code(&phone, "/v1/history/undo", &body), "not_allowed");
    let danger = json!({"id":id,"permissions":{"danger":true}});
    d.post("/phones/update", danger, 200);
    let question = phone.post("/v1/history/undo", body.clone())["confirm"].clone();
    assert!(file.exists());
    phone.post("/v1/history/undo", signed(&phone, &body, &question));
    assert!(!file.exists());
    assert_eq!(phone.get("/v1/history")["undo"], json!([]));
}

#[test]
fn a_phone_that_may_only_look_reads_no_personal_things_and_changes_nothing() {
    let look = json!({"chat":false,"approve":false,"tools":false});
    let (d, phone) = ready(json!({}), look);
    let system = phone.get("/v1/system");
    assert!(system["memory"]["total"].as_u64().unwrap() > 0);
    assert!(system["graphs"]["cpu"].is_array());
    assert!(
        !phone.get("/v1/programs")["programs"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    for path in ["work", "check", "spending"] {
        assert_eq!(phone.get(&format!("/v1/{path}"))["ok"], true);
    }
    for path in [
        "missed",
        "history",
        "calendar",
        "contacts?q=a",
        "mail",
        "facts",
        "routines",
    ] {
        let (status, reply) = phone
            .call("GET", &format!("/v1/{path}"), &Value::Null)
            .unwrap();
        assert_eq!(
            (status, &reply["code"]),
            (403, &json!("not_allowed")),
            "{path}"
        );
    }
    for path in [
        "power",
        "media",
        "home",
        "routines",
        "routines/run",
        "programs/stop",
        "history/undo",
        "calendar",
        "facts",
    ] {
        let body = json!({"request_id":"look-1","action":"lock","name":"x"});
        assert_eq!(
            code(&phone, &format!("/v1/{path}"), &body),
            "not_allowed",
            "{path}"
        );
    }
    assert_eq!((pressed(&d), history(&d)), (String::new(), vec![]));
}

#[test]
fn facts_and_clocks_come_without_the_settings_around_them() {
    let config = json!({"ui":{"clock_zones":["Asia/Tokyo"]},
        "agent":{"remembered_facts":[{"text":"The boat is blue","local_only":true,"prompt":""}]}});
    let (d, phone) = ready(config, json!({}));
    assert_eq!(phone.get("/v1/calendar")["clocks"][0]["label"], "Tokyo");
    let old = phone.get("/v1/facts")["facts"][0].clone();
    assert_eq!(old["text"], "The boat is blue");
    let edit = json!({"request_id":"fact-1","action":"edit","old":old,"fact":"The boat is red"});
    let reply = phone.post("/v1/facts", edit);
    assert_eq!(reply["facts"][0]["text"], "The boat is red");
    assert!(reply["settings"].is_null(), "{reply}");
    let stale = json!({"request_id":"fact-2","action":"delete","old":old});
    assert_eq!(code(&phone, "/v1/facts", &stale), "invalid");
    assert!(!history(&d).last().unwrap().to_string().contains("boat"));
}
