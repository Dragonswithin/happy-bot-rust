//! Files on their way to a phone, from the outside: only from folders that were opened
//! for it, whole and continued after a break, and what Happy Bot made at its request.
use super::{
    phone_fixture::*,
    turns::{answer, mock, request, tool},
    *,
};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn sum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn names(list: &Value) -> Vec<&str> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect()
}
fn code(phone: &FakePhone, method: &str, path: &str, body: Value) -> String {
    let (_, reply) = phone.call(method, path, &body).unwrap();
    reply["code"].as_str().unwrap_or("allowed").to_owned()
}
fn listing(folder: &Path) -> String {
    let path: String =
        url::form_urlencoded::byte_serialize(folder.to_str().unwrap().as_bytes()).collect();
    format!("/v1/files?path={path}")
}
/// Opens exactly these folders for reading, as the Settings page does.
fn open_folders(d: &Daemon, folders: &[&Path]) {
    let id = d.get("/phones")["phones"][0]["id"].clone();
    d.post(
        "/phones/update",
        json!({"id":id,"read_folders":folders}),
        200,
    );
}
fn ready() -> (Daemon, FakePhone, PathBuf) {
    let root = make_root();
    let home = root.path().join("home");
    for folder in ["Documents/Plans", "Documents/.hidden", "Private"] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    fs::write(home.join("Documents/Harbour.txt"), "Boats and ropes").unwrap();
    fs::write(home.join("Documents/.hidden/key.txt"), "hidden").unwrap();
    fs::write(home.join("Documents/.secret"), "hidden").unwrap();
    fs::write(home.join("Private/key.txt"), "private").unwrap();
    let d = phone_daemon_in(root, json!({}));
    switch_on(&d);
    let phone = paired(&d, json!({}));
    (d, phone, home)
}

#[test]
fn a_phone_reads_only_in_folders_that_were_opened_for_it() {
    let (d, phone, home) = ready();
    let documents = home.join("Documents");
    let ask = |path: &Path| code(&phone, "POST", "/v1/downloads", json!({"path":path}));
    // A new phone reads nowhere, and does not learn what is there.
    assert_eq!(names(&phone.get("/v1/files")), [""; 0]);
    for path in [
        &documents.join("Harbour.txt"),
        &documents.join("nothing"),
        &home,
    ] {
        assert_eq!(ask(path), "not_allowed");
        assert_eq!(
            code(&phone, "GET", &listing(path), Value::Null),
            "not_allowed"
        );
    }

    open_folders(&d, &[&documents]);
    std::os::unix::fs::symlink(home.join("Private"), documents.join("way out")).unwrap();
    std::os::unix::fs::symlink(home.join("Private/key.txt"), documents.join("key.txt")).unwrap();
    std::os::unix::fs::symlink(documents.join("Plans"), documents.join("Same plans")).unwrap();
    fs::hard_link(home.join("Private/key.txt"), documents.join("copy.txt")).unwrap();
    assert_eq!(names(&phone.get("/v1/files")), ["Documents"]);
    let list = phone.get(&listing(&documents));
    assert_eq!(
        names(&list),
        ["Plans", "Same plans", "Harbour plan.pdf", "Harbour.txt"]
    );
    assert_eq!(list["items"][3]["size"], 15);
    let data = d.root.path().join("data/happy-bot");
    for path in [
        &home.join("Private/key.txt"),
        &documents.join("../Private/key.txt"),
        &documents.join("way out/key.txt"),
        &documents.join("key.txt"),
        &documents.join("copy.txt"),
        &documents.join(".secret"),
        &documents.join(".hidden/key.txt"),
        &data.join("phones/phones.json"),
        &PathBuf::from("/etc/hostname"),
        &PathBuf::from("Harbour.txt"),
    ] {
        assert_eq!(ask(path), "not_allowed", "{}", path.display());
    }
    assert_eq!(ask(&documents.join("nothing")), "not_found");
    // Another phone's reference and a made-up one are worth nothing.
    let made = phone.post(
        "/v1/downloads",
        json!({"path":documents.join("Harbour.txt")}),
    );
    let bytes = format!("/v1/downloads/{}/bytes", made["id"].as_str().unwrap());
    let other = paired(&d, json!({}));
    assert_eq!(code(&other, "GET", &bytes, Value::Null), "not_found");
    // Taking the folder away counts at once, also for what was prepared.
    assert_eq!(phone.fetch(&bytes).2, b"Boats and ropes");
    open_folders(&d, &[]);
    let phones = d.get("/phones");
    let folders: Vec<_> = phones["phones"].as_array().unwrap().iter().collect();
    assert!(folders.iter().all(|p| p["read_folders"] == json!([])));
    assert_eq!(code(&phone, "GET", &bytes, Value::Null), "not_allowed");
}

#[test]
fn a_broken_download_continues_with_the_same_version_only() {
    let (d, phone, home) = ready();
    let documents = home.join("Documents");
    open_folders(&d, &[&documents]);
    let file = documents.join("Big.bin");
    let whole: Vec<u8> = (0..700_000u32).flat_map(|n| n.to_le_bytes()).collect();
    fs::write(&file, &whole).unwrap();
    let ready = phone.post("/v1/downloads", json!({"path":file}));
    assert_eq!(ready["name"], "Big.bin");
    assert_eq!(ready["size"], whole.len());
    assert_eq!(ready["sha256"], sum(&whole));
    let bytes = format!("/v1/downloads/{}/bytes", ready["id"].as_str().unwrap());
    let (status, head, all) = phone.fetch(&bytes);
    assert_eq!(status, 200);
    assert!(head.contains("content-length: 2800000"), "{head}");
    assert_eq!(all, whole);
    assert_eq!(
        phone.fetch(&format!("{bytes}?at=2000001")).2,
        whole[2_000_001..]
    );
    assert_eq!(phone.fetch(&format!("{bytes}?at=2800000")).2, b"");
    assert_eq!(phone.fetch(&format!("{bytes}?at=2800001")).0, 400);
    // The same file gives the same reference, so a phone may ask again at any time.
    assert_eq!(phone.post("/v1/downloads", json!({"path":file})), ready);
    assert_eq!(
        phone.post("/v1/downloads", json!({"id":ready["id"]})),
        ready
    );
    // A rest of the old one is never sent from the new one.
    fs::write(&file, b"short and new").unwrap();
    assert_eq!(
        code(&phone, "GET", &format!("{bytes}?at=5"), Value::Null),
        "conflict"
    );
    let fresh = phone.post("/v1/downloads", json!({"path":file}));
    assert_ne!(fresh["id"], ready["id"]);
    assert_eq!(fresh["sha256"], sum(b"short and new"));
}

#[test]
fn what_happy_bot_made_for_a_phone_can_be_fetched_by_it() {
    let (server, root, mut config) = mock();
    config["approval_policy"] = json!("danger");
    let d = phone_daemon_in(root, config);
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let path = d.root.path().join("home/Report.txt");
    let turn = phone.post(
        "/v1/ask",
        json!({"request_id":"request-1","message":"Write a report"}),
    );
    let (mut peer, _) = request(&server);
    tool(
        &mut peer,
        "write_text_file",
        json!({"path":path,"mode":"create","content":"All is well"}),
    );
    answer(request(&server).0, "It is written.");
    let events = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
    let made = phone
        .stream(&events)
        .map(|(_, e)| e)
        .find(|e| e["type"] == "tool_result")
        .unwrap();
    let offered = &made["files"][0];
    assert_eq!(
        (&offered["name"], &offered["size"]),
        (&json!("Report.txt"), &json!(11))
    );
    assert!(made["made"].is_null(), "{made}");
    let ready = phone.post("/v1/downloads", json!({"id":offered["id"]}));
    assert_eq!(ready["sha256"], sum(b"All is well"));
    let bytes = format!("/v1/downloads/{}/bytes", ready["id"].as_str().unwrap());
    assert_eq!(phone.fetch(&bytes).2, b"All is well");
    // The saved chat offers it again, and only to the phone that asked for it.
    phone.stream(&events).last().unwrap();
    let chat = format!(
        "/v1/conversations/{}",
        turn["conversation_id"].as_str().unwrap()
    );
    let result = |phone: &FakePhone| {
        let saved = phone.get(&chat);
        let events = saved["events"].as_array().unwrap().clone();
        events
            .into_iter()
            .find(|e| e["type"] == "tool_result")
            .unwrap()
    };
    assert_eq!(result(&phone)["files"], json!([offered]));
    let other = result(&paired(&d, json!({})));
    assert!(
        other["files"].is_null() && other["made"].is_null(),
        "{other}"
    );
}
