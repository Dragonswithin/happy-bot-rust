//! Files, voice and direct changes from a phone, from the outside: transfers that break
//! off and continue, saves that happen once and only in open folders, attachments, and
//! what a phone does without a model. Every program is a fake on the test's own `PATH`.
//! `phone_once` uses the helpers here for pictures that a phone sends by itself.
use super::{
    phone_fixture::*,
    turns::{answer, mock, request},
    *,
};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub(super) fn sum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub(super) fn announce(phone: &FakePhone, id: &str, name: &str, bytes: &[u8]) -> Value {
    phone.post(
        "/v1/uploads",
        json!({"id":id,"name":name,"size":bytes.len(),"sha256":sum(bytes)}),
    )
}
/// Sends a whole file.
pub(super) fn upload(phone: &FakePhone, id: &str, name: &str, bytes: &[u8]) {
    assert_eq!(announce(phone, id, name, bytes)["received"], 0);
    let path = format!("/v1/uploads/{id}?at=0");
    let (status, done) = phone.bytes("PUT", &path, bytes, bytes.len());
    assert_eq!((status, &done["whole"]), (200, &json!(true)), "{done}");
}
fn waiting(d: &Daemon) -> usize {
    fs::read_dir(d.root.path().join("data/happy-bot/phones/uploads")).map_or(0, |list| list.count())
}
fn history(d: &Daemon) -> String {
    fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl")).unwrap_or_default()
}
/// A daemon whose home has a Downloads folder, and a phone paired with it.
pub(super) fn ready(config: Value, permissions: Value) -> (Daemon, FakePhone, PathBuf) {
    let root = make_root();
    let downloads = root.path().join("home/Downloads");
    fs::create_dir_all(&downloads).unwrap();
    let mut config = config;
    config["folders"] = json!({"Downloads":downloads});
    let d = phone_daemon_in(root, config);
    switch_on(&d);
    let phone = paired(&d, permissions);
    (d, phone, downloads)
}

#[test]
fn a_broken_transfer_continues_and_is_saved_once() {
    let (d, phone, downloads) = ready(json!({}), json!({}));
    let folder = phone.get("/v1/folders")["write"][0].clone();
    assert_eq!(folder["name"], "Downloads");
    let bytes: Vec<u8> = (0..700_000u32).flat_map(|n| n.to_le_bytes()).collect();
    assert_eq!(
        announce(&phone, "file-1", "Holiday.pdf", &bytes)["whole"],
        false
    );
    // The connection breaks after a part of it.
    phone.bytes("PUT", "/v1/uploads/file-1?at=0", &bytes, 1_000_000);
    let end = Instant::now() + Duration::from_secs(5);
    let here = loop {
        let here = announce(&phone, "file-1", "Holiday.pdf", &bytes)["received"]
            .as_u64()
            .unwrap() as usize;
        if here == 1_000_000 {
            break here;
        }
        assert!(Instant::now() < end, "only {here} bytes were kept");
        thread::sleep(Duration::from_millis(20));
    };
    // It cannot be used yet, and the rest only fits in its place.
    let save = json!({"folder":folder["path"]});
    let path = "/v1/uploads/file-1/save";
    assert_eq!(phone.call("POST", path, &save).unwrap().0, 404);
    let (status, _) = phone.bytes("PUT", "/v1/uploads/file-1?at=5", b"x", 1);
    assert_eq!(status, 409);
    let rest = &bytes[here..];
    let (status, done) = phone.bytes(
        "PUT",
        &format!("/v1/uploads/file-1?at={here}"),
        rest,
        rest.len(),
    );
    assert_eq!((status, &done["whole"]), (200, &json!(true)), "{done}");
    // Saved whole under its name, and a repeated request finds the same file.
    fs::write(downloads.join("Holiday.pdf"), "already here").unwrap();
    let saved = phone.post(path, save.clone());
    assert_eq!(saved["name"], "Holiday 2.pdf");
    assert_eq!(saved["sha256"], sum(&bytes));
    assert_eq!(fs::read(downloads.join("Holiday 2.pdf")).unwrap(), bytes);
    assert_eq!(phone.post(path, save), saved);
    assert_eq!(
        announce(&phone, "file-1", "Holiday.pdf", &bytes)["saved"],
        saved
    );
    assert_eq!(fs::read_dir(&downloads).unwrap().count(), 2);
    assert_eq!(
        fs::read_to_string(downloads.join("Holiday.pdf")).unwrap(),
        "already here"
    );
    let log = history(&d);
    assert!(log.contains("save_from_phone") && log.contains("Test phone"));
    // Damaged bytes never count as the file.
    announce(&phone, "file-2", "a.txt", b"right");
    let (status, refused) = phone.bytes("PUT", "/v1/uploads/file-2?at=0", b"wrong", 5);
    assert_eq!((status, &refused["code"]), (400, &json!("checksum")));
    assert_eq!(announce(&phone, "file-2", "a.txt", b"right")["received"], 0);
    phone.post("/v1/uploads/file-2/cancel", json!({}));
    // Removing the phone removes what it sent and did not use.
    upload(&phone, "file-3", "b.txt", b"left over");
    let id = d.get("/phones")["phones"][0]["id"].clone();
    d.post("/phones/remove", json!({"id":id}), 200);
    assert_eq!(waiting(&d), 0);
}

#[test]
fn a_phone_saves_only_where_it_may() {
    let (d, phone, downloads) = ready(json!({}), json!({}));
    let home = downloads.parent().unwrap().to_owned();
    upload(&phone, "file-1", "../../.config/evil.desktop", b"text");
    let refuse = |folder: &Path, code: &str| {
        let body = json!({"folder":folder});
        let (_, reply) = phone
            .call("POST", "/v1/uploads/file-1/save", &body)
            .unwrap();
        assert_eq!(reply["code"], code, "{reply}");
    };
    refuse(&home.join("Documents"), "not_allowed");
    refuse(&downloads.join("../Documents"), "invalid");
    refuse(&downloads.join("missing"), "not_found");
    std::os::unix::fs::symlink(home.join("Documents"), downloads.join("link")).unwrap();
    refuse(&downloads.join("link"), "invalid");
    refuse(&d.root.path().join("data/happy-bot"), "denied");
    let saved = phone.post(
        "/v1/uploads/file-1/save",
        json!({"folder":downloads,"name":"../notes.txt"}),
    );
    assert_eq!(saved["path"], json!(downloads.join("_notes.txt")));
    // The computer decides which folders are open, and whether this phone may change things.
    let id = d.get("/phones")["phones"][0]["id"].clone();
    d.post(
        "/phones/update",
        json!({"id":id,"write_folders":[home.join("Documents")]}),
        200,
    );
    upload(&phone, "file-2", "b.txt", b"text");
    let path = "/v1/uploads/file-2/save";
    let old = phone.call("POST", path, &json!({"folder":downloads}));
    assert_eq!(old.unwrap().1["code"], "not_allowed");
    let change = json!({"id":id,"permissions":{"approve":false}});
    d.post("/phones/update", change, 200);
    let new = json!({"folder":home.join("Documents")});
    assert_eq!(
        phone.call("POST", path, &new).unwrap().1["code"],
        "not_allowed"
    );
    for (path, body) in [
        ("/v1/notes", json!({"request_id":"note-1","text":"x"})),
        ("/v1/tasks", json!({"request_id":"note-1","text":"x"})),
        ("/v1/open", json!({"url":"https://example.com"})),
    ] {
        assert_eq!(
            phone.call("POST", path, &body).unwrap().1["code"],
            "not_allowed"
        );
    }
    let change = json!({"id":id,"permissions":{"chat":false}});
    d.post("/phones/update", change, 200);
    let more = json!({"id":"file-9","name":"c","size":1,"sha256":"0".repeat(64)});
    assert_eq!(phone.call("POST", "/v1/uploads", &more).unwrap().0, 403);
}

#[test]
fn a_question_takes_its_files_along_once() {
    let (server, _, mut config) = mock();
    config["models"]["bot"]["vision"] = json!(true);
    let (d, phone, _) = ready(config, json!({}));
    let picture = b"\x89PNG\r\n\x1a\nfixture";
    upload(&phone, "file-1", "Boat.png", picture);
    upload(&phone, "file-2", "List.txt", b"bread and butter");
    let question =
        |id: &str, files: Value| json!({"request_id":id,"message":"What is this?","uploads":files});
    let early = question("ask-0001", json!(["file-1", "file-7"]));
    assert_eq!(phone.call("POST", "/v1/ask", &early).unwrap().0, 404);
    let turn = phone.post("/v1/ask", question("ask-0001", json!(["file-1", "file-2"])));
    let (peer, body) = request(&server);
    let asked = body["messages"].as_array().unwrap().last().unwrap()["content"].to_string();
    assert!(asked.contains("bread and butter"), "{asked}");
    assert!(asked.contains("data:image/png;base64,"), "{asked}");
    assert!(
        asked.contains("Boat.png") && !asked.contains("uploads/"),
        "{asked}"
    );
    answer(peer, "A boat");
    let events = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
    let last = phone.stream(&events).last().unwrap().1;
    assert_eq!(last["stop"], "answered", "{last}");
    assert_eq!(waiting(&d), 0, "a question uses its files up");
    assert_eq!(
        phone.post("/v1/ask", question("ask-0001", json!(["file-1", "file-2"]))),
        turn
    );
    let chat = format!(
        "/v1/conversations/{}",
        turn["conversation_id"].as_str().unwrap()
    );
    assert_eq!(
        phone.get(&chat)["events"][0],
        json!({"type":"user","text":"What is this?","files":["Boat.png","List.txt"]})
    );
}

#[test]
fn a_picture_is_refused_plainly_without_a_model_that_sees() {
    let (_server, _, config) = mock();
    let (_d, phone, _) = ready(config, json!({}));
    upload(&phone, "file-1", "Boat.png", b"\x89PNG\r\n\x1a\nfixture");
    let body = json!({"request_id":"ask-0001","message":"What is this?","uploads":["file-1"]});
    let turn = phone.post("/v1/ask", body);
    let events = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
    let last = phone.stream(&events).last().unwrap().1;
    assert_eq!(last["type"], "error");
    assert_eq!(last["code"], "attachment");
    assert!(
        last["message"]
            .as_str()
            .unwrap()
            .contains("model with vision")
    );
}

#[test]
fn notes_tasks_links_and_text_need_no_model() {
    let (d, phone, downloads) = ready(json!({}), json!({}));
    let root = d.root.path().to_owned();
    fakes::program(
        &root,
        "xdg-open",
        &format!("echo \"$1\" >> '{}'", root.join("opened").display()),
    );
    fakes::program(
        &root,
        "tesseract",
        "/usr/bin/cat > /dev/null\necho ' Mind the gap '",
    );
    let note = json!({"request_id":"note-0001","text":"Buy  bread"});
    assert_eq!(phone.post("/v1/notes", note.clone())["ok"], true);
    assert_eq!(phone.post("/v1/notes", note)["repeated"], true);
    let documents = downloads.parent().unwrap().join("Documents");
    let notes = fs::read_to_string(documents.join("Notes.md")).unwrap();
    assert_eq!(notes.matches("Buy bread").count(), 1, "{notes}");
    // A refused one may be sent again under the same id.
    let bad = json!({"request_id":"task-0001","text":"Call","due":"soon"});
    assert_eq!(phone.call("POST", "/v1/tasks", &bad).unwrap().0, 400);
    let good = json!({"request_id":"task-0001","text":"Call Ana","due":"2031-05-06"});
    assert!(phone.post("/v1/tasks", good)["repeated"].is_null());
    let tasks = d.get("/tasks")["tasks"].clone();
    assert_eq!(
        (&tasks[0]["text"], &tasks[0]["due"]),
        (&json!("Call Ana"), &json!("2031-05-06"))
    );
    phone.post("/v1/open", json!({"url":"https://example.com/a?b=1"}));
    let file = json!({"url":"file:///etc/passwd"});
    assert_eq!(phone.call("POST", "/v1/open", &file).unwrap().0, 400);
    upload(&phone, "file-1", "Sign.png", b"\x89PNG\r\n\x1a\nfixture");
    assert_eq!(
        phone.post("/v1/uploads/file-1/text", json!({}))["text"],
        "Mind the gap"
    );
    let end = Instant::now() + Duration::from_secs(5);
    while fs::read_to_string(root.join("opened")).unwrap_or_default()
        != "https://example.com/a?b=1\n"
    {
        assert!(Instant::now() < end, "the link was not opened");
        thread::sleep(Duration::from_millis(20));
    }
    let log = history(&d);
    for tool in ["add_note", "add_todo", "open_url"] {
        assert!(log.contains(tool), "{tool}");
    }
    assert!(!log.contains("passwd"));
}

#[test]
fn a_phone_is_heard_and_spoken_to() {
    let root = make_root();
    let model = root.path().join("voice.onnx");
    fs::write(&model, "weights").unwrap();
    fs::write(root.path().join("voice.onnx.json"), "{}").unwrap();
    let log = root.path().join("heard.wav");
    fakes::program(
        root.path(),
        "whisper-cli",
        &format!(
            "for last; do :; done\n/usr/bin/cp \"$last\" '{}'\necho ' What is the time? '",
            log.display()
        ),
    );
    fakes::program(
        root.path(),
        "piper",
        "/usr/bin/cat > /dev/null\nwhile [ $# -gt 0 ]; do [ \"$1\" = --output_file ] && out=$2; shift; done\nprintf 'RIFF....WAVE' > \"$out\"",
    );
    let config =
        json!({"voice":{"input_engine":"whisper_cli","whisper_model":model,"piper_model":model}});
    let d = phone_daemon_in(root, config);
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let setup = phone.get("/v1/status")["setup"].clone();
    assert_eq!(
        (&setup["hear"], &setup["speak"]),
        (&json!(true), &json!(true))
    );
    let sound: Vec<u8> = (0..16000)
        .flat_map(|i| (if i % 20 < 10 { 900i16 } else { -900 }).to_le_bytes())
        .collect();
    let (status, heard) = phone.bytes("POST", "/v1/voice/text", &sound, sound.len());
    assert_eq!((status, &heard["text"]), (200, &json!("What is the time?")));
    let wav = fs::read(&log).unwrap();
    assert_eq!(wav.len(), 44 + sound.len());
    let quiet = vec![0u8; 32000];
    let (_, reply) = phone.bytes("POST", "/v1/voice/text", &quiet, quiet.len());
    assert_eq!(reply["code"], "no_speech");
    let text = "It is **noon**. ".repeat(40);
    let (status, head, wav) = phone.file("/v1/voice/speak", &json!({"text":text}));
    assert_eq!((status, wav.as_slice()), (200, b"RIFF....WAVE".as_slice()));
    let parts = head
        .lines()
        .find_map(|l| l.strip_prefix("happy-bot-parts: "))
        .unwrap()
        .to_owned();
    assert!(parts.parse::<usize>().unwrap() > 1);
    let past = json!({"text":text,"part":99});
    assert_eq!(phone.file("/v1/voice/speak", &past).0, 400);
    let runtime = d.root.path().join("runtime/happy-bot");
    let left = fs::read_dir(runtime).unwrap().flatten();
    assert_eq!(
        left.filter(|e| e.path().is_dir()).count(),
        0,
        "no sound stays behind"
    );
}

#[test]
fn rewriting_uses_the_desktops_rules() {
    let (server, _, config) = mock();
    let (_d, phone, _) = ready(config, json!({}));
    let body = json!({"text":" teh boat ","style":"fix"});
    let model = thread::spawn(move || {
        let (peer, body) = request(&server);
        answer(peer, "the boat");
        body.to_string()
    });
    let done = phone.post("/v1/rewrite", body);
    assert_eq!(
        (&done["text"], &done["replaces"]),
        (&json!(" the boat "), &json!(true))
    );
    assert!(!model.join().unwrap().contains("tools"));
}
