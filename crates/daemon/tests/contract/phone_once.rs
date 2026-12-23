//! Pictures that a phone sends by itself (`once` on a save), from the outside: the same
//! file makes no second copy, a run of them is one line of the history that counts them,
//! and Undo takes back what is still as it was saved. `gio` is a fake on the test's own
//! `PATH` that removes what it is told to move to the trash.
use super::{
    phone_files::{announce, ready, sum, upload},
    phone_fixture::*,
    *,
};

/// Sends a picture and saves it with `once`.
fn send(phone: &FakePhone, id: &str, name: &str, bytes: &[u8], folder: &Path) -> Value {
    upload(phone, id, name, bytes);
    save(phone, id, folder)
}
fn save(phone: &FakePhone, id: &str, folder: &Path) -> Value {
    let body = json!({"folder":folder,"once":true});
    phone.post(&format!("/v1/uploads/{id}/save"), body)
}
/// The rows of the action history about saves, with their arguments read.
fn rows(d: &Daemon) -> Vec<Value> {
    fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|row| serde_json::from_str::<Value>(row).unwrap())
        .filter(|row| row["tool"] == "save_from_phone")
        .map(|row| serde_json::from_str(row["arguments"].as_str().unwrap()).unwrap())
        .collect()
}
fn count(folder: &Path) -> usize {
    fs::read_dir(folder).unwrap().count()
}
/// Undoes the newest change with the fingerprint that it asks for.
fn undo(d: &Daemon, phone: &FakePhone, request: &str) -> Value {
    let id = d.get("/phones")["phones"][0]["id"].clone();
    let danger = json!({"id":id,"permissions":{"danger":true}});
    d.post("/phones/update", danger, 200);
    let change = phone.get("/v1/history")["undo"][0].clone();
    let mut body = json!({"request_id":request,"id":change["id"]});
    let question = phone.post("/v1/history/undo", body.clone())["confirm"].clone();
    assert!(
        question["detail"]
            .as_str()
            .unwrap()
            .contains("still as it was saved"),
        "{question}"
    );
    body["challenge"] = question["challenge"].clone();
    body["signature"] = phone.confirm(&question, "allow").into();
    phone.post("/v1/history/undo", body)
}

#[test]
fn the_same_picture_is_kept_once_and_a_run_is_one_line() {
    let (mut d, phone, downloads) = ready(json!({}), json!({}));
    let features = phone.get("/v1/status")["link"]["features"].clone();
    assert!(features.as_array().unwrap().contains(&json!("once")));
    let first = send(&phone, "file-1", "One.jpg", b"picture one", &downloads);
    assert_eq!(
        first,
        json!({"ok":true,"name":"One.jpg","path":downloads.join("One.jpg"),"folder":downloads,
            "size":11,"sha256":sum(b"picture one"),"undo":true})
    );
    assert_eq!(rows(&d).len(), 1);
    assert_eq!(rows(&d)[0]["path"], json!(downloads.join("One.jpg")));
    send(&phone, "file-2", "Two.jpg", b"picture two", &downloads);
    send(&phone, "file-3", "Three.jpg", b"picture three", &downloads);
    // Three pictures are one row that counts them, and one change to undo.
    let run = rows(&d);
    assert_eq!(run.len(), 1, "{run:?}");
    assert_eq!(
        (&run[0]["count"], &run[0]["folder"], &run[0]["path"]),
        (&json!(3), &json!(downloads), &Value::Null)
    );
    let seen = phone.get("/v1/history");
    assert_eq!(seen["actions"].as_array().unwrap().len(), 1, "{seen}");
    assert_eq!(
        seen["actions"][0]["what"],
        format!("Save 3 files from phone into {}", downloads.display())
    );
    assert_eq!(seen["actions"][0]["phone"], "Test phone");
    assert_eq!(seen["undo"].as_array().unwrap().len(), 1, "{seen}");
    assert_eq!(seen["undo"][0]["what"], "Saved 3 files from Test phone");
    // The first one again: its first answer, no second copy and no new line.
    let mut again = first.clone();
    again["repeated"] = json!(true);
    assert_eq!(
        send(&phone, "file-4", "Again.jpg", b"picture one", &downloads),
        again
    );
    assert_eq!(save(&phone, "file-4", &downloads), again);
    assert_eq!(count(&downloads), 3);
    assert_eq!(rows(&d), run);
    // The checksum is enough: nothing has to be sent a second time.
    announce(&phone, "file-5", "Unsent.jpg", b"picture two");
    let unsent = save(&phone, "file-5", &downloads);
    assert_eq!(
        (&unsent["repeated"], &unsent["name"]),
        (&json!(true), &json!("Two.jpg"))
    );
    assert_eq!(count(&downloads), 3);
    // It is remembered for that folder. Another folder gets its own copy.
    let other = downloads.parent().unwrap().join("Pictures");
    fs::create_dir_all(&other).unwrap();
    let id = d.get("/phones")["phones"][0]["id"].clone();
    let folders = json!({"id":id,"write_folders":[downloads, other]});
    d.post("/phones/update", folders, 200);
    let there = send(&phone, "file-6", "One.jpg", b"picture one", &other);
    assert_eq!(
        (&there["repeated"], &there["path"]),
        (&Value::Null, &json!(other.join("One.jpg")))
    );
    let run = rows(&d);
    assert_eq!(run.len(), 1, "one phone, one run: {run:?}");
    assert_eq!(
        (&run[0]["count"], &run[0]["folder"]),
        (&json!(4), &Value::Null)
    );
    let seen = phone.get("/v1/history");
    assert_eq!(seen["actions"][0]["what"], "Save 4 files from phone");
    // A save without `once` is an ordinary one: a second copy, and the end of the run.
    upload(&phone, "file-7", "One.jpg", b"picture one");
    let plain = phone.post("/v1/uploads/file-7/save", json!({"folder":downloads}));
    assert_eq!(
        (&plain["name"], &plain["repeated"]),
        (&json!("One 2.jpg"), &Value::Null)
    );
    send(&phone, "file-8", "Four.jpg", b"picture four", &downloads);
    let all = rows(&d);
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!(all[0]["count"], 4);
    assert!(all[1]["count"].is_null() && all[1]["run"].is_null());
    assert_eq!(
        (&all[2]["count"], &all[2]["path"]),
        (&json!(1), &json!(downloads.join("Four.jpg")))
    );
    assert_ne!(all[0]["run"], all[2]["run"]);
    assert_eq!(
        phone.get("/v1/history")["undo"].as_array().unwrap().len(),
        3
    );
    // What was saved is still known after a restart, and a new run begins.
    let port = d.get("/phones")["port"].clone();
    d.stop();
    let root = std::mem::replace(&mut d.root, tempfile::tempdir().unwrap());
    let d = start_again(root);
    phones_until(&d, |v| v["state"] == "on" && v["port"] == port);
    assert_eq!(
        send(&phone, "file-9", "Late.jpg", b"picture one", &downloads),
        again
    );
    send(&phone, "file-10", "Five.jpg", b"picture five", &downloads);
    let all = rows(&d);
    assert_eq!((all.len(), &all[3]["count"]), (4, &json!(1)), "{all:?}");
    assert_eq!(count(&downloads), 6);
    // Removing the phone removes what was remembered about it.
    let lists = d.root.path().join("data/happy-bot/phones/once");
    assert_eq!(count(&lists), 1);
    d.post("/phones/remove", json!({"id":id}), 200);
    assert_eq!(count(&lists), 0);
}

#[test]
fn undo_takes_a_run_back_and_leaves_what_changed() {
    let (d, phone, downloads) = ready(json!({}), json!({}));
    fakes::program(d.root.path(), "gio", r#"/usr/bin/rm -- "$3""#);
    for (id, name) in [
        ("file-1", "One.jpg"),
        ("file-2", "Two.jpg"),
        ("file-3", "Three.jpg"),
    ] {
        send(&phone, id, name, name.as_bytes(), &downloads);
    }
    fs::write(downloads.join("Two.jpg"), "edited on the computer").unwrap();
    let done = undo(&d, &phone, "undo-0001");
    assert_eq!(
        done["message"],
        "Moved 2 of 3 files to the trash. One had changed or was gone and stayed as it is."
    );
    assert!(!downloads.join("One.jpg").exists() && !downloads.join("Three.jpg").exists());
    assert_eq!(
        fs::read_to_string(downloads.join("Two.jpg")).unwrap(),
        "edited on the computer"
    );
    assert_eq!(phone.get("/v1/history")["undo"], json!([]));
    // What Undo took away may come again. What stayed is still known.
    let back = send(&phone, "file-4", "One.jpg", b"One.jpg", &downloads);
    assert_eq!(
        (&back["repeated"], &back["name"]),
        (&Value::Null, &json!("One.jpg"))
    );
    let stayed = send(&phone, "file-5", "Two.jpg", b"Two.jpg", &downloads);
    assert_eq!(stayed["repeated"], true);
    // The run that was undone is over: this is a new one of one file.
    let saves = rows(&d);
    let newest = saves.last().unwrap();
    assert_eq!(
        (&newest["count"], &newest["path"]),
        (&json!(1), &json!(downloads.join("One.jpg")))
    );
    assert_ne!(saves[0]["run"], newest["run"]);
    let single = undo(&d, &phone, "undo-0002");
    assert_eq!(
        single["message"],
        format!(
            "Moved {} to the trash.",
            downloads.join("One.jpg").display()
        )
    );
    assert!(!downloads.join("One.jpg").exists());
}

#[test]
fn undo_says_so_when_nothing_is_as_it_was() {
    let (d, phone, downloads) = ready(json!({}), json!({}));
    fakes::program(d.root.path(), "gio", r#"/usr/bin/rm -- "$3""#);
    send(&phone, "file-1", "One.jpg", b"picture one", &downloads);
    fs::remove_file(downloads.join("One.jpg")).unwrap();
    let id = d.get("/phones")["phones"][0]["id"].clone();
    let danger = json!({"id":id,"permissions":{"danger":true}});
    d.post("/phones/update", danger, 200);
    let change = phone.get("/v1/history")["undo"][0].clone();
    let mut body = json!({"request_id":"undo-0001","id":change["id"]});
    let question = phone.post("/v1/history/undo", body.clone())["confirm"].clone();
    body["challenge"] = question["challenge"].clone();
    body["signature"] = phone.confirm(&question, "allow").into();
    let (status, reply) = phone.call("POST", "/v1/history/undo", &body).unwrap();
    assert_eq!(
        (status, &reply["code"]),
        (409, &json!("conflict")),
        "{reply}"
    );
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("nothing was undone")
    );
    // The picture that the person deleted does not come back by itself.
    let again = send(&phone, "file-2", "One.jpg", b"picture one", &downloads);
    assert_eq!(again["repeated"], true);
    assert_eq!(count(&downloads), 0);
}
