//! A chat that a phone held by itself, from the outside: it arrives once, begins with a
//! notice, reads like any saved chat on both sides and goes on with the computer's own
//! model. `phone_fixture` plays the phone and a scripted model answers the question that
//! follows. The limits of the link contract are tried one by one.
use super::{
    phone_fixture::*,
    turns::{answer, mock, request},
    *,
};

const PATH: &str = "/v1/conversations/handover";

/// A daemon with a scripted model and one paired phone.
fn ready(change: Value, permissions: Value) -> (std::net::TcpListener, Daemon, FakePhone) {
    let (server, _, mut config) = mock();
    for (key, value) in change.as_object().unwrap() {
        config[key] = value.clone();
    }
    let d = phone_daemon(config);
    switch_on(&d);
    let phone = paired(&d, permissions);
    (server, d, phone)
}
fn held(request: &str) -> Value {
    json!({"request_id":request,"title":"Lakes of Slovenia","started":1_766_000_000,
        "model":"small-phone-model","entries":[
            {"who":"user","text":"Name a lake","at":1_766_000_001},
            {"who":"assistant","text":"Lake Bohinj","at":1_766_000_004},
            {"who":"user","text":"And a hill","at":1_766_000_050},
            {"who":"assistant","text":"Triglav","at":1_766_000_055}]})
}
fn saved(d: &Daemon) -> Vec<Value> {
    d.get("/conversations")["conversations"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_held_chat_arrives_once_and_goes_on_here() {
    let (server, mut d, phone) = ready(json!({}), json!({}));
    let features = phone.get("/v1/status")["link"]["features"].clone();
    assert!(features.as_array().unwrap().contains(&json!("handover")));
    let first = phone.post(PATH, held("handover-1"));
    let chat = first["conversation_id"].as_str().unwrap().to_owned();
    assert_eq!(first, json!({"ok":true,"conversation_id":chat}));
    // The same request again is the same chat, and another request is another one.
    assert_eq!(phone.post(PATH, held("handover-1")), first);
    let list = saved(&d);
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(
        (&list[0]["title"], &list[0]["requests"], &list[0]["created"]),
        (
            &json!("Lakes of Slovenia"),
            &json!(2),
            &json!(1_766_000_000.0)
        )
    );
    assert_ne!(phone.post(PATH, held("handover-2")), first);
    assert_eq!(saved(&d).len(), 2);
    // It begins with the notice and reads the same on both sides.
    let there = phone.get(&format!("/v1/conversations/{chat}"));
    let here = d.get(&format!("/conversation?id={chat}"));
    assert_eq!(here["events"], there["events"]);
    assert_eq!(there["model"], "small-phone-model");
    let events = there["events"].as_array().unwrap();
    let kinds: Vec<_> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "notice",
            "user",
            "text_delta",
            "done",
            "user",
            "text_delta",
            "done"
        ]
    );
    let notice = events[0]["message"].as_str().unwrap();
    assert!(
        notice.starts_with("Test phone held this chat by itself on ")
            && notice.contains("could not reach this computer")
            && notice.contains("small-phone-model"),
        "{notice}"
    );
    assert_eq!(
        events[3],
        json!({"type":"done","stop":"answered","model":"small-phone-model"})
    );
    let exported = phone.get(&format!("/v1/conversations/{chat}/markdown"));
    assert!(
        exported["markdown"]
            .as_str()
            .unwrap()
            .ends_with("## You\n\nAnd a hill\n\n## Happy Bot\n\nTriglav\n")
    );
    let found = phone.get("/v1/find/chats?q=bohinj");
    let hits = found["hits"].as_array().unwrap();
    assert!(hits.iter().any(|hit| hit["id"] == chat), "{found}");
    assert_eq!(hits[0]["who"], "assistant");
    // The next question goes to the computer's model with what was said on the phone.
    let ask = json!({"request_id":"ask-0001","message":"And a river","conversation_id":chat});
    let turn = phone.post("/v1/ask", ask);
    assert_eq!(turn["conversation_id"], chat);
    let (peer, body) = request(&server);
    let sent = body["messages"].to_string();
    for said in [
        "Name a lake",
        "Lake Bohinj",
        "Triglav",
        "And a river",
        "small-phone-model",
    ] {
        assert!(sent.contains(said), "{said}: {sent}");
    }
    answer(peer, "The Soča");
    let stream = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
    assert_eq!(phone.stream(&stream).last().unwrap().1["stop"], "answered");
    let longer = phone.get(&format!("/v1/conversations/{chat}"));
    assert_eq!(longer["events"].as_array().unwrap().len(), 10, "{longer}");
    // A restart forgets neither the request nor the chat.
    let port = d.get("/phones")["port"].clone();
    d.stop();
    let root = std::mem::replace(&mut d.root, tempfile::tempdir().unwrap());
    let d = start_again(root);
    phones_until(&d, |v| v["state"] == "on" && v["port"] == port);
    assert_eq!(phone.post(PATH, held("handover-1")), first);
    assert_eq!(saved(&d).len(), 2);
    // Deleted on the computer, it does not come back with the same request.
    d.post("/conversations/delete", json!({"id":chat}), 200);
    assert_eq!(phone.post(PATH, held("handover-1")), first);
    assert_eq!(saved(&d).len(), 1);
}

#[test]
fn a_lost_ledger_finds_the_chat_that_is_here_already() {
    let (_server, mut d, phone) = ready(json!({}), json!({}));
    let first = phone.post(PATH, held("handover-1"));
    let port = d.get("/phones")["port"].clone();
    d.stop();
    fs::remove_file(d.root.path().join("data/happy-bot/phones/requests.json")).unwrap();
    let root = std::mem::replace(&mut d.root, tempfile::tempdir().unwrap());
    let d = start_again(root);
    phones_until(&d, |v| v["state"] == "on" && v["port"] == port);
    let mut changed = held("handover-1");
    changed["title"] = json!("Another title");
    assert_eq!(phone.post(PATH, changed), first);
    let list = saved(&d);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["title"], "Lakes of Slovenia");
}

#[test]
fn what_does_not_fit_the_contract_is_refused_and_nothing_is_kept() {
    let (_server, d, phone) = ready(json!({}), json!({}));
    let refused = |body: Value, status: u16, code: &str| {
        let (got, reply) = phone.call("POST", PATH, &body).unwrap();
        assert_eq!(
            (got, reply["code"].as_str().unwrap_or_default()),
            (status, code),
            "{reply}"
        );
        assert!(reply["error"].as_str().is_some_and(|e| e.len() > 10));
    };
    let with = |key: &str, value: Value| {
        let mut body = held("handover-1");
        body[key] = value;
        body
    };
    let entry = json!({"who":"user","text":"x","at":1});
    refused(with("request_id", json!("no")), 400, "invalid");
    refused(with("started", json!("yesterday")), 400, "invalid");
    refused(with("entries", json!([])), 400, "invalid");
    refused(
        with("entries", json!(vec![entry.clone(); 401])),
        400,
        "invalid",
    );
    refused(
        with("entries", json!([{"who":"system","text":"x","at":1}])),
        400,
        "invalid",
    );
    refused(
        with("entries", json!([{"who":"user","text":"x"}])),
        400,
        "invalid",
    );
    // More than 1 MiB is not read at all.
    let long = json!([{"who":"user","text":"x".repeat(1024 * 1024),"at":1}]);
    refused(with("entries", long), 400, "invalid");
    assert!(saved(&d).is_empty());
    // 400 entries are fine, and a request id belongs to one kind of request.
    let most = with("entries", json!(vec![entry; 400]));
    let chat = phone.post(PATH, most)["conversation_id"].clone();
    assert_eq!(
        d.get(&format!("/conversation?id={}", chat.as_str().unwrap()))["events"]
            .as_array()
            .unwrap()
            .len(),
        401
    );
    phone.post("/v1/notes", json!({"request_id":"note-0001","text":"x"}));
    refused(held("note-0001"), 409, "conflict");
    // Handing over is part of chatting.
    let id = d.get("/phones")["phones"][0]["id"].clone();
    let look = json!({"id":id,"permissions":{"chat":false,"approve":false,"tools":false}});
    d.post("/phones/update", look, 200);
    refused(held("handover-3"), 403, "not_allowed");
    assert_eq!(saved(&d).len(), 1);
}

#[test]
fn nothing_is_kept_while_saving_chats_is_off() {
    let (_server, d, phone) = ready(json!({"history_days":0}), json!({}));
    assert_eq!(phone.get("/v1/status")["setup"]["history"], false);
    let (status, reply) = phone.call("POST", PATH, &held("handover-1")).unwrap();
    assert_eq!(
        (status, &reply["code"]),
        (403, &json!("disabled")),
        "{reply}"
    );
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("stays on the phone")
    );
    assert!(saved(&d).is_empty());
    assert!(!d.root.path().join("data/happy-bot/conversations").exists());
}
