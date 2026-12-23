//! Tasks, notes, reminders, typed commands and quick controls from a phone, from the
//! outside: each change happens once, under the phone's name, and only with `approve`.
//! The programs that would change a real desktop are fakes on the test's own `PATH`.
use super::{fakes::program, phone_fixture::*, *};

fn ready(permissions: Value) -> (Daemon, FakePhone) {
    let root = make_root();
    program(
        root.path(),
        "wpctl",
        r#"cd "$(/usr/bin/dirname "$0")"
case "$1" in
get-volume) level=0.50; mute=; if test -f level; then read -r level <level; fi
  if test -f mute; then read -r m <mute; if test "$m" = 1; then mute=" [MUTED]"; fi; fi
  echo "Volume: $level$mute";;
set-volume) echo "$3" >level;;
set-mute) echo "$3" >mute;;
*) exit 9;;
esac"#,
    );
    program(root.path(), "notify-send", "exit 0");
    program(
        root.path(),
        "loginctl",
        r#"echo "$*" >>"$(/usr/bin/dirname "$0")/loginctl.log""#,
    );
    let documents = root.path().join("home/Documents");
    let d = phone_daemon_in(root, json!({"folders":{"Documents":documents}}));
    switch_on(&d);
    let phone = paired(&d, permissions);
    (d, phone)
}
fn history(d: &Daemon) -> Vec<Value> {
    fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn tasks_and_notes_are_read_and_changed_once() {
    let (d, phone) = ready(json!({}));
    phone.post(
        "/v1/tasks",
        json!({"request_id":"make-1","text":"Water the plants","due":"2099-01-02","repeat":"daily"}),
    );
    let task = phone.get("/v1/tasks")["tasks"][0].clone();
    assert_eq!(task["text"], "Water the plants");
    let path = format!("/v1/tasks/{}", task["id"].as_str().unwrap());
    let done = json!({"request_id":"done-1","action":"complete"});
    let after = phone.post(&path, done.clone());
    // A repeating task leaves its successor, and a repeated request no second one.
    assert_eq!(after["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(phone.post(&path, done)["repeated"], true);
    assert_eq!(d.get("/tasks")["tasks"].as_array().unwrap().len(), 2);
    phone.post(
        &path,
        json!({"request_id":"edit-1","action":"edit","text":"Water the garden","done":true}),
    );
    let tasks = d.get("/tasks")["tasks"].clone();
    assert!(
        tasks
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["text"] == "Water the garden")
    );
    for (id, body) in [
        (
            "nothing",
            json!({"request_id":"edit-2","action":"complete"}),
        ),
        ("nothing", json!({"request_id":"edit-3","action":"create"})),
    ] {
        let path = format!("/v1/tasks/{id}");
        assert_eq!(phone.call("POST", &path, &body).unwrap().0, 400);
    }

    phone.post(
        "/v1/notes",
        json!({"request_id":"note-1","text":"First thought"}),
    );
    phone.post(
        "/v1/notes",
        json!({"request_id":"note-2","text":"Second thought"}),
    );
    let notes = phone.get("/v1/notes")["notes"].clone();
    assert!(
        notes[0].as_str().unwrap().ends_with("Second thought"),
        "{notes}"
    );
    assert!(!notes[0].as_str().unwrap().starts_with('-'));
    let found = phone.get("/v1/notes?contains=first")["notes"].clone();
    assert_eq!(found.as_array().unwrap().len(), 1);
    let tools: Vec<_> = history(&d)
        .iter()
        .map(|r| {
            assert_eq!(r["phone"], "Test phone", "{r}");
            r["tool"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(
        tools,
        [
            "add_todo",
            "complete_todo",
            "edit_todo",
            "add_note",
            "add_note"
        ]
    );
}

#[test]
fn reminders_and_timers_come_from_the_phone() {
    let (d, phone) = ready(json!({}));
    let at = 4_070_908_800_i64;
    let ask = json!({"request_id":"rem-1","text":"Call the harbour","at":at});
    phone.post("/v1/reminders", ask.clone());
    assert_eq!(phone.post("/v1/reminders", ask)["repeated"], true);
    phone.post(
        "/v1/reminders",
        json!({"request_id":"rem-2","text":"Tea","in_minutes":3,"kind":"alarm"}),
    );
    let list = phone.get("/v1/reminders")["reminders"].clone();
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(
        (&list[0]["text"], &list[0]["kind"]),
        (&json!("Tea"), &json!("alarm"))
    );
    assert_eq!(list[1]["at"], at);
    let path = format!("/v1/reminders/{}/cancel", list[1]["id"].as_str().unwrap());
    phone.post(&path, json!({"request_id":"rem-3"}));
    assert_eq!(
        d.get("/reminders")["reminders"].as_array().unwrap().len(),
        1
    );
    let bad = json!({"request_id":"rem-4","text":"Late","at":1000});
    assert_eq!(phone.call("POST", "/v1/reminders", &bad).unwrap().0, 400);
}

#[test]
fn typed_commands_and_quick_controls_answer_with_the_state() {
    let (d, phone) = ready(json!({}));
    let hit = phone.get("/v1/search?q=volume%2030");
    assert_eq!(hit["command"]["title"], "Set the volume to 30%");
    assert!(phone.get("/v1/search?q=volume")["command"].is_null());
    let run = json!({"request_id":"cmd-1","text":"volume 30"});
    assert_eq!(phone.post("/v1/commands", run.clone())["ok"], true);
    assert_eq!(phone.post("/v1/commands", run)["repeated"], true);
    assert_eq!(phone.get("/v1/quick")["volume"]["percent"], 30);
    // The power buttons are not commands, and a phone gets nothing dangerous here.
    for text in ["shutdown", "restart", "lock && echo"] {
        let body = json!({"request_id":format!("no-{}", text.len()),"text":text});
        assert_eq!(phone.call("POST", "/v1/commands", &body).unwrap().0, 400);
    }
    let muted = phone.post("/v1/quick", json!({"setting":"mute","value":true}));
    assert_eq!(muted["volume"], json!({"percent":30,"muted":true}));
    let open = phone.post("/v1/quick", json!({"setting":"mute","value":false}));
    assert_eq!(open["volume"]["muted"], false);
    phone.post("/v1/quick", json!({"setting":"lock","value":true}));
    let log = fs::read_to_string(d.root.path().join("bin/loginctl.log")).unwrap();
    assert_eq!(log.trim(), "lock-session");
    for body in [
        json!({"setting":"lock","value":false}),
        json!({"setting":"shutdown","value":true}),
        json!({"setting":"volume","value":151}),
        json!({"setting":"volume"}),
    ] {
        assert_eq!(
            phone.call("POST", "/v1/quick", &body).unwrap().0,
            400,
            "{body}"
        );
    }
    let last = history(&d).pop().unwrap();
    assert_eq!(
        (&last["phone"], &last["risk"]),
        (&json!("Test phone"), &json!("change"))
    );
}

#[test]
fn a_phone_that_may_only_look_changes_nothing() {
    let (d, phone) = ready(json!({"approve":false}));
    phone.get("/v1/tasks");
    phone.get("/v1/notes");
    phone.get("/v1/reminders");
    phone.get("/v1/quick");
    assert!(phone.get("/v1/search?q=lock")["command"].is_null());
    for (path, body) in [
        (
            "/v1/tasks/x",
            json!({"request_id":"no-1","action":"delete"}),
        ),
        (
            "/v1/reminders",
            json!({"request_id":"no-2","text":"x","in_minutes":5}),
        ),
        ("/v1/reminders/x/cancel", json!({"request_id":"no-3"})),
        ("/v1/commands", json!({"request_id":"no-4","text":"lock"})),
        ("/v1/quick", json!({"setting":"lock","value":true})),
    ] {
        let (status, reply) = phone.call("POST", path, &body).unwrap();
        assert_eq!(
            (status, &reply["code"]),
            (403, &json!("not_allowed")),
            "{path}"
        );
    }
    assert!(history(&d).is_empty());
}
