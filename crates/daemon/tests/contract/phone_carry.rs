//! Carrying things between a phone and the computer, from the outside: a chat to the
//! computer's window and back by code, the open window's picture, files and a project
//! folder of the computer for a question, and pictures that are made and changed.
//! Desktop, picture service and model are fakes of the test.
use super::{
    desktop_context::session::{change_settings, desktop, programs, read_log},
    phone_fixture::*,
    picture_fixture::{Fixture, PNG},
    turns::{answer, mock, request},
    *,
};
use sha2::{Digest, Sha256};
use std::net::TcpListener;

fn code(phone: &FakePhone, path: &str, body: &Value) -> String {
    let (_, reply) = phone.call("POST", path, body).unwrap();
    reply["code"].as_str().unwrap_or("allowed").to_owned()
}
fn ready(root: TempDir, config: Value) -> (Daemon, FakePhone) {
    let d = phone_daemon_in(root, config);
    switch_on(&d);
    let phone = paired(&d, json!({}));
    (d, phone)
}
fn asked(phone: &FakePhone, server: &TcpListener, body: Value) -> (Value, Value) {
    let turn = phone.post("/v1/ask", body);
    let (peer, sent) = request(server);
    answer(peer, "Fine");
    let events = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
    phone.stream(&events).last().unwrap();
    (turn, sent)
}
fn update(d: &Daemon, mut change: Value) {
    change["id"] = d.get("/phones")["phones"][0]["id"].clone();
    d.post("/phones/update", change, 200);
}

#[test]
fn a_chat_moves_to_the_computer_and_back() {
    let (server, root, config) = mock();
    let (d, phone) = ready(root, config);
    let (turn, _) = asked(
        &phone,
        &server,
        json!({"request_id":"ask-0001","message":"Hello"}),
    );
    let id = turn["conversation_id"].as_str().unwrap();
    let show = format!("/v1/conversations/{id}/show");
    thread::scope(|scope| {
        let window = scope.spawn(|| d.get("/app/wait?seen=0"));
        thread::sleep(Duration::from_millis(300));
        phone.post(&show, json!({}));
        assert_eq!(window.join().unwrap()["action"], format!("chat:{id}"));
    });
    // Without a window or a desktop to open one in, it says so.
    assert_eq!(code(&phone, &show, &json!({})), "unavailable");
    // The computer offers its code only while a phone is there to read it.
    assert_eq!(d.get("/health")["phones"], true);
    let back = d.get(&format!("/phones/chat?id={id}"));
    assert!(back["qr"].as_array().unwrap().len() > 20);
    let uri = back["uri"].as_str().unwrap();
    assert!(uri.starts_with("happybot://chat?v=1&k=") && uri.ends_with(&format!("&i={id}")));

    let hidden = json!({"request_id":"ask-0002","message":"Secret","temporary":true});
    let (turn, _) = asked(&phone, &server, hidden);
    let id = turn["conversation_id"].as_str().unwrap();
    let show = format!("/v1/conversations/{id}/show");
    assert_eq!(code(&phone, &show, &json!({})), "invalid");
    update(&d, json!({"permissions":{"approve":false}}));
    assert_eq!(code(&phone, &show, &json!({})), "not_allowed");
}

#[test]
fn the_open_window_is_seen_only_when_asked_for_and_allowed() {
    let (server, root, mut config) = mock();
    config["models"]["bot"]["vision"] = true.into();
    programs(root.path());
    let _bus = desktop(root.path());
    let (d, phone) = ready(root, config);
    let front = phone.get("/v1/window");
    assert_eq!(front["title"], "notes.txt — Kate", "{front}");
    assert_eq!(read_log(d.root.path(), "spectacle"), "");
    let wrong = json!({"window":"{elsewhere}"});
    assert_eq!(code(&phone, "/v1/window", &wrong), "conflict");
    let shot = phone.post("/v1/window", json!({"window":front["window"]}));
    let picture = format!("/v1/pictures/{}", shot["picture"].as_str().unwrap());
    assert!(phone.fetch(&picture).2.starts_with(b"\x89PNG"));
    let question = |id: &str, window: &Value| json!({"request_id":id,"message":"What is this?","window":window});
    let (_, sent) = asked(&phone, &server, question("ask-0001", &shot["id"]));
    let sent = sent.to_string();
    assert!(sent.contains("data:image/png;base64,") && sent.contains("notes.txt"));
    let guessed = question("ask-0002", &json!("f".repeat(32)));
    assert_eq!(code(&phone, "/v1/ask", &guessed), "not_found");
    // The history says that a picture was taken, and not what the window was called.
    let kept = fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl")).unwrap();
    assert!(kept.contains("picture_of_window") && !kept.contains("notes.txt"));

    update(&d, json!({"permissions":{"approve":false}}));
    let again = json!({"window":front["window"]});
    assert_eq!(code(&phone, "/v1/window", &again), "not_allowed");
    change_settings(&d, |c| c["agent"]["app_context"] = "off".into());
    assert_eq!(phone.get("/v1/window")["reason"], "off");
}

#[test]
fn a_question_takes_files_and_a_folder_of_the_computer_only_when_opened() {
    let (server, root, config) = mock();
    let project = root.path().join("home/Projects/Boat");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("List.txt"), "tar and rope").unwrap();
    let (d, phone) = ready(root, config);
    let question = json!({"request_id":"ask-0001","message":"What do I need?",
        "files":[project.join("List.txt")],"project":project});
    assert_eq!(code(&phone, "/v1/ask", &question), "not_allowed");
    update(&d, json!({"read_folders":[project]}));
    let (_, sent) = asked(&phone, &server, question);
    let sent = sent.to_string();
    assert!(sent.contains("tar and rope"), "{sent}");
    assert!(sent.contains(project.to_str().unwrap()), "{sent}");
    for wrong in [
        json!({"files":[d.root.path().join("home/Documents/Harbour plan.pdf")]}),
        json!({"files":[project.join("../../Documents/Harbour plan.pdf")]}),
        json!({"project":d.root.path().join("home")}),
    ] {
        let mut body = json!({"request_id":"ask-0002","message":"And this?"});
        for (key, value) in wrong.as_object().unwrap() {
            body[key] = value.clone();
        }
        assert_eq!(code(&phone, "/v1/ask", &body), "not_allowed", "{wrong}");
    }
    let nine = vec![project.join("List.txt"); 9];
    let many = json!({"request_id":"ask-0003","message":"All","files":nine});
    assert_eq!(code(&phone, "/v1/ask", &many), "invalid");
}

fn finished(phone: &FakePhone) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let job = phone.get("/v1/drawing")["job"].clone();
        if job["state"] != "working" {
            assert_eq!(job["state"], "done", "{job}");
            return job;
        }
        assert!(Instant::now() < end, "no picture: {job}");
        thread::sleep(Duration::from_millis(30));
    }
}
#[test]
fn pictures_are_made_changed_kept_and_deleted_from_a_phone() {
    let f = Fixture::start();
    let config = json!({"pictures":{"enabled":true,"service":"openai","url":f.url(),
        "model":"sd","own_server":true,"family_safe":true}});
    let (d, phone) = ready(make_root(), config);
    let state = phone.get("/v1/drawing");
    assert_eq!(
        (&state["offered"], &state["family_safe"]),
        (&json!(true), &json!(true))
    );
    let make =
        json!({"request_id":"draw-0001","prompt":"A lighthouse","size":"wide","as_written":true});
    phone.post("/v1/drawing", make.clone());
    let job = finished(&phone);
    assert_eq!(phone.post("/v1/drawing", make)["repeated"], true);
    assert_eq!(f.requests("/v1/images/generations").len(), 1);
    assert!(!job.to_string().contains(".png"), "{job}");
    let made = &job["pictures"][0];
    let bytes = |record: &Value| {
        let path = format!("/v1/pictures/{}", record["picture"].as_str().unwrap());
        phone.fetch(&path).2
    };
    assert_eq!(bytes(made), PNG);

    // A photo from the phone is changed in the same session.
    let sum: String = Sha256::digest(PNG)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let upload = json!({"id":"photo-1","name":"Boat.png","size":PNG.len(),"sha256":sum});
    phone.post("/v1/uploads", upload);
    phone.bytes("PUT", "/v1/uploads/photo-1?at=0", PNG, PNG.len());
    let session = job["session"].as_str().unwrap();
    let night = json!({"request_id":"draw-0002","prompt":"make it night","session":session,
        "uploads":["photo-1"]});
    phone.post("/v1/drawing", night);
    finished(&phone);
    assert_eq!(f.requests("/v1/images/edits").len(), 1);
    let listed = phone.get("/v1/conversations?pictures=true")["conversations"].clone();
    assert_eq!(
        (&listed[0]["kind"], &listed[0]["id"]),
        (&json!("pictures"), &json!(session))
    );
    assert_eq!(phone.get("/v1/conversations")["conversations"], json!([]));
    let path = format!("/v1/drawing/sessions/{session}");
    let kept = phone.get(&path)["pictures"].clone();
    assert_eq!(kept.as_array().unwrap().len(), 2);
    assert_eq!(bytes(&kept[1]), PNG);

    // Only what was made here can be changed: a path is not a picture's id.
    for wrong in ["/etc/passwd", "home/Documents/Harbour plan.pdf"] {
        let body = json!({"request_id":"draw-0003","prompt":"x","edit":[wrong]});
        assert_eq!(code(&phone, "/v1/drawing", &body), "invalid");
    }
    let refused = json!({"request_id":"draw-0004","prompt":"a nude figure","as_written":true});
    phone.post("/v1/drawing", refused);
    let end = Instant::now() + Duration::from_secs(10);
    while phone.get("/v1/drawing")["job"]["state"] != "failed" {
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(30));
    }
    let saved = phone.post("/v1/drawing/save", json!({"id":made["id"]}));
    let name = saved["name"].as_str().unwrap();
    assert!(
        d.root
            .path()
            .join("home/Pictures/Happy Bot")
            .join(name)
            .is_file()
    );
    phone.post(
        "/v1/drawing/delete",
        json!({"id":made["id"],"session":session}),
    );
    assert_eq!(phone.get(&path)["pictures"].as_array().unwrap().len(), 1);
    update(&d, json!({"permissions":{"approve":false}}));
    let more = json!({"request_id":"draw-0005","prompt":"A boat"});
    assert_eq!(code(&phone, "/v1/drawing", &more), "not_allowed");
}
