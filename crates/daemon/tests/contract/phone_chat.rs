//! Chat from a phone, from the outside: turns that outlive the connection, requests
//! that never run twice, approvals under each phone's rights, and temporary chats.
//! A scripted model answers, and `phone_fixture` plays the phone.
use super::{
    phone_fixture::*,
    turns::{answer, ask, mock, request, tool},
    *,
};

fn text(s: &mut TcpStream, text: &str) {
    let row = json!({"choices":[{"delta":{"content":text}}]});
    write!(s, "data: {row}\n\n").unwrap();
}
/// A daemon with a scripted model and one paired phone.
fn chatting(change: Value, permissions: Value) -> (std::net::TcpListener, Daemon, FakePhone) {
    let (server, _, mut config) = mock();
    for (key, value) in change.as_object().unwrap() {
        config[key] = value.clone();
    }
    let d = phone_daemon(config);
    switch_on(&d);
    let phone = paired(&d, permissions);
    (server, d, phone)
}
fn send_ask(phone: &FakePhone, id: &str, message: &str) -> Value {
    phone.post("/v1/ask", json!({"request_id":id,"message":message}))
}
fn events(turn: &Value) -> String {
    format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap())
}
/// Reads the state feed until `ready` holds for a snapshot. The long beat makes sure
/// that a change arrives by itself and not with the next heartbeat.
fn feed_until(phone: &FakePhone, ready: impl Fn(&Value) -> bool) -> Value {
    phone
        .stream("/v1/feed?beat=300")
        .map(|(_, state)| state)
        .find(|state| ready(state))
        .unwrap()
}
fn approval(phone: &FakePhone) -> Value {
    feed_until(phone, |s| s["approvals"][0].is_object())["approvals"][0].clone()
}
fn history(d: &Daemon) -> Vec<Value> {
    fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|row| serde_json::from_str(row).unwrap())
        .collect()
}

#[test]
fn a_turn_outlives_its_connection_and_never_runs_twice() {
    let (server, mut d, phone) = chatting(json!({}), json!({}));
    let turn = send_ask(&phone, "request-1", "Name a lake");
    let chat = turn["conversation_id"].as_str().unwrap().to_owned();
    assert!(!chat.is_empty(), "known before the model answers");
    let (mut peer, body) = request(&server);
    let asked = body["messages"].as_array().unwrap().last().unwrap()["content"].to_string();
    assert!(asked.contains("on their phone"), "{asked}");
    text(&mut peer, "Lake ");
    let mut stream = phone.stream(&events(&turn));
    let first = stream.next().unwrap();
    assert_eq!((first.0, &first.1["type"]), (1, &json!("start")));
    assert!(first.1["tools"].is_null());
    assert_eq!(first.1["message"], "Name a lake");
    let (seen, _) = stream
        .find(|(_, e)| e["type"] == "text_delta" && e["text"] == "Lake ")
        .unwrap();
    // A second request has to wait, and its id stays unused until it runs.
    let early = json!({"request_id":"request-2","message":"And a sea","conversation_id":chat});
    let (status, refused) = phone.call("POST", "/v1/ask", &early).unwrap();
    assert_eq!((status, &refused["code"]), (409, &json!("busy")));
    // The connection is gone. The same request arrives again: it is the same turn.
    drop(stream);
    assert_eq!(send_ask(&phone, "request-1", "Name a lake"), turn);
    let running = phone.get("/v1/turns")["turns"][0].clone();
    assert_eq!(running["running"], true);
    assert_eq!(running["phone"], "Test phone");
    answer(peer, "Bohinj");
    let rest: Vec<_> = phone
        .stream(&format!("{}?after={seen}", events(&turn)))
        .collect();
    assert_eq!(rest[0].0, seen + 1);
    assert!(rest.iter().any(|(_, e)| e["text"] == "Bohinj"));
    assert_eq!(rest.last().unwrap().1["type"], "done");
    // Desktop and phone add to the same conversation, and both see all of it.
    let stream = ask(&d, json!({"message":"And a hill","conversation_id":chat}));
    let (peer, body) = request(&server);
    assert!(body.to_string().contains("Lake Bohinj"));
    answer(peer, "Triglav");
    assert_eq!(stream.last().unwrap()["stop"], "answered");
    let here = d.get(&format!("/conversation?id={chat}"));
    let there = phone.get(&format!("/v1/conversations/{chat}"));
    assert_eq!(here["events"].as_array().unwrap().len(), 6);
    assert_eq!(here["events"], there["events"]);
    // A restart forgets the turn but not the request.
    let port = d.get("/phones")["port"].clone();
    d.stop();
    let root = std::mem::replace(&mut d.root, tempfile::tempdir().unwrap());
    let d = start_again(root);
    phones_until(&d, |v| v["state"] == "on" && v["port"] == port);
    let again = send_ask(&phone, "request-1", "Name a lake");
    assert_eq!(again["gone"], true);
    assert_eq!(again["conversation_id"], chat);
    assert_eq!(phone.get("/v1/turns")["turns"], json!([]));
}

#[test]
fn stop_ends_the_turn_and_keeps_who_stopped_it() {
    let (server, d, phone) = chatting(json!({}), json!({}));
    let turn = send_ask(&phone, "request-1", "Tell me everything");
    let (mut peer, _) = request(&server);
    text(&mut peer, "First");
    let mut stream = phone.stream(&events(&turn));
    stream.find(|(_, e)| e["text"] == "First").unwrap();
    phone.post(
        &format!("/v1/turns/{}/stop", turn["turn"].as_str().unwrap()),
        json!({}),
    );
    let (_, last) = stream.last().unwrap();
    assert_eq!(last["stop"], "cancelled");
    assert_eq!(last["stopped_by"], "Test phone");
    // The computer can stop a phone's turn as well.
    let turn = send_ask(&phone, "request-2", "Again");
    let (_peer, _) = request(&server);
    d.post(
        "/cancel",
        json!({"conversation_id":turn["conversation_id"]}),
        200,
    );
    let (_, last) = phone.stream(&events(&turn)).last().unwrap();
    assert_eq!(last["message"], "Stopped at the computer.");
    let saved = phone.get(&format!(
        "/v1/conversations/{}",
        turn["conversation_id"].as_str().unwrap()
    ));
    assert_eq!(
        saved["events"].as_array().unwrap().last().unwrap()["message"],
        "Stopped at the computer."
    );
}

#[test]
fn a_phone_approves_under_its_own_name_and_grants() {
    let (server, d, phone) = chatting(json!({"approval_policy":"changes"}), json!({}));
    let home = d.root.path().join("home");
    let write = |name: &str| json!({"path":home.join(name),"mode":"create","content":"Hello"});
    // Remembered on the desktop: counts for the desktop only.
    let mut stream = ask(&d, json!({"message":"make a file"}));
    let (mut peer, _) = request(&server);
    tool(&mut peer, "write_text_file", write("desk.txt"));
    let event = stream.find(|e| e["type"] == "approval_required").unwrap();
    assert_eq!(event["can_remember"], true, "{event}");
    d.post(
        "/approve",
        json!({"id":event["id"],"decision":"allow","remember":true}),
        200,
    );
    answer(request(&server).0, "Done");
    assert_eq!(stream.last().unwrap()["stop"], "answered");

    let turn = send_ask(&phone, "request-1", "make another");
    let (mut peer, _) = request(&server);
    tool(&mut peer, "write_text_file", write("phone.txt"));
    let event = approval(&phone);
    assert_eq!(event["may_answer"], true);
    assert_eq!(event["turn"], turn["turn"]);
    assert_eq!(event["asked_by"], "Test phone");
    let path = format!("/v1/approvals/{}", event["id"].as_str().unwrap());
    let consent = json!({"decision":"allow","remember":true});
    phone.post(&path, consent.clone());
    let (status, _) = phone.call("POST", &path, &consent).unwrap();
    assert_eq!(status, 404, "an approval is answered once");
    answer(request(&server).0, "Done");
    let all: Vec<_> = phone.stream(&events(&turn)).map(|(_, e)| e).collect();
    let resolved = all
        .iter()
        .find(|e| e["type"] == "approval_resolved")
        .unwrap();
    assert_eq!(resolved["by"], "Test phone");
    assert!(home.join("phone.txt").exists());
    let row = history(&d).pop().unwrap();
    assert_eq!(row["phone"], "Test phone");
    assert_eq!(row["answered_on"], "Test phone");
    // Its own grant holds for its next request.
    let turn = send_ask(&phone, "request-2", "one more");
    let (mut peer, _) = request(&server);
    tool(&mut peer, "write_text_file", write("third.txt"));
    answer(request(&server).0, "Done");
    assert_eq!(
        phone.stream(&events(&turn)).last().unwrap().1["stop"],
        "answered"
    );
    assert_eq!(history(&d).pop().unwrap()["outcome"], "ran without asking");
    // Declined: nothing changes.
    let turn = send_ask(&phone, "request-3", "delete it");
    let (mut peer, _) = request(&server);
    tool(
        &mut peer,
        "make_directory",
        json!({"path":home.join("Folder")}),
    );
    let event = approval(&phone);
    phone.post(
        &format!("/v1/approvals/{}", event["id"].as_str().unwrap()),
        json!({"decision":"deny"}),
    );
    let (_, last) = phone.stream(&events(&turn)).last().unwrap();
    assert_eq!(last["actions"][0]["outcome"], "declined");
    assert!(!home.join("Folder").exists());
}

#[test]
fn dangerous_actions_need_the_right_and_a_signature() {
    let settings = json!({"approval_policy":"danger","skynet_mode":true});
    let (server, d, phone) = chatting(settings, json!({}));
    let home = d.root.path().join("home");
    let doomed = home.join("Documents/Harbour plan.pdf");
    let remove = json!({"command":format!("rm -rf '{}'", doomed.display())});
    std::os::unix::fs::symlink("/usr/bin/rm", d.root.path().join("bin/rm")).unwrap();
    // Skynet mode is on for the desktop. It does not reach the phone.
    let turn = send_ask(&phone, "request-1", "clean up");
    let (mut peer, _) = request(&server);
    tool(&mut peer, "run_command", remove.clone());
    let event = approval(&phone);
    assert_eq!(event["risk"], "danger");
    assert_eq!(event["may_answer"], false);
    let path = format!("/v1/approvals/{}", event["id"].as_str().unwrap());
    let signed = json!({"decision":"allow","signature":phone.confirm(&event, "allow")});
    let (status, refused) = phone.call("POST", &path, &signed).unwrap();
    assert_eq!((status, &refused["code"]), (403, &json!("not_allowed")));
    // The right is given at the computer while the request waits.
    let id = d.get("/phones")["phones"][0]["id"].clone();
    d.post(
        "/phones/update",
        json!({"id":id,"permissions":{"danger":true}}),
        200,
    );
    assert_eq!(approval(&phone)["may_answer"], true);
    for wrong in [
        json!({"decision":"allow"}),
        json!({"decision":"allow","signature":phone.confirm(&event, "deny")}),
        json!({"decision":"allow","signature":FakePhone::new(1).confirm(&event, "allow")}),
    ] {
        let (status, refused) = phone.call("POST", &path, &wrong).unwrap();
        assert_eq!((status, &refused["code"]), (403, &json!("not_confirmed")));
    }
    assert!(doomed.exists());
    phone.post(&path, signed);
    answer(request(&server).0, "Done");
    phone.stream(&events(&turn)).last().unwrap();
    assert!(!doomed.exists());
    let row = history(&d).pop().unwrap();
    assert_eq!(row["risk"], "danger");
    assert_eq!(row["answered_on"], "Test phone");
}

#[test]
fn a_question_from_a_locked_phone_changes_nothing_by_itself() {
    // Neither a relaxed policy nor a tool remembered for this phone counts for it.
    let (server, d, phone) = chatting(json!({"approval_policy":"danger"}), json!({}));
    let folder = d.root.path().join("home/Locked");
    let body = json!({"request_id":"request-1","message":"make a folder","ask_first":true});
    let turn = phone.post("/v1/ask", body);
    let (mut peer, _) = request(&server);
    tool(&mut peer, "make_directory", json!({"path":folder}));
    let event = approval(&phone);
    assert_eq!(
        (&event["risk"], &event["can_remember"]),
        (&json!("change"), &json!(false))
    );
    assert!(!folder.exists());
    let path = format!("/v1/approvals/{}", event["id"].as_str().unwrap());
    phone.post(&path, json!({"decision":"allow"}));
    answer(request(&server).0, "Done");
    phone.stream(&events(&turn)).last().unwrap();
    assert!(folder.exists());
}

#[test]
fn without_the_right_to_approve_only_the_computer_answers() {
    let settings = json!({"approval_policy":"danger"});
    let (server, d, phone) = chatting(settings, json!({"approve":false}));
    let home = d.root.path().join("home");
    let turn = send_ask(&phone, "request-1", "make a folder");
    let (mut peer, _) = request(&server);
    // The policy would let the desktop do this without asking.
    tool(
        &mut peer,
        "make_directory",
        json!({"path":home.join("Folder")}),
    );
    let event = approval(&phone);
    assert_eq!(event["may_answer"], false);
    assert_eq!(event["can_remember"], false);
    let path = format!("/v1/approvals/{}", event["id"].as_str().unwrap());
    for decision in ["allow", "deny"] {
        let (status, refused) = phone
            .call("POST", &path, &json!({"decision":decision}))
            .unwrap();
        assert_eq!((status, &refused["code"]), (403, &json!("not_allowed")));
    }
    assert!(!home.join("Folder").exists());
    d.post(
        "/approve",
        json!({"id":event["id"],"decision":"allow"}),
        200,
    );
    answer(request(&server).0, "Done");
    phone.stream(&events(&turn)).last().unwrap();
    assert!(home.join("Folder").exists());
    // Without chat there is nothing to ask, read or stop.
    let id = d.get("/phones")["phones"][0]["id"].clone();
    d.post(
        "/phones/update",
        json!({"id":id,"permissions":{"chat":false}}),
        200,
    );
    for (method, path) in [
        ("POST", "/v1/ask"),
        ("GET", "/v1/turns"),
        ("GET", "/v1/conversations"),
        ("GET", "/v1/approvals"),
        ("GET", "/v1/context"),
    ] {
        let (status, refused) = phone
            .call(method, path, &json!({"request_id":"later","message":"Hi"}))
            .unwrap();
        assert_eq!(
            (status, &refused["code"]),
            (403, &json!("not_allowed")),
            "{path}"
        );
    }
}

#[test]
fn temporary_chats_stay_with_their_phone_and_removal_ends_everything() {
    let (server, d, phone) = chatting(json!({}), json!({}));
    let other = paired(&d, json!({}));
    let turn = phone.post(
        "/v1/ask",
        json!({"request_id":"request-1","message":"A secret","temporary":true}),
    );
    answer(request(&server).0, "Kept quiet");
    phone.stream(&events(&turn)).last().unwrap();
    let chat = turn["conversation_id"].as_str().unwrap();
    let kept = phone.get(&format!("/v1/conversations/{chat}"));
    assert_eq!(kept["temporary"], true);
    assert_eq!(phone.get("/v1/turns")["turns"][0]["temporary"], true);
    // Not in any list, for anyone else, or on disk.
    assert_eq!(other.get("/v1/turns")["turns"], json!([]));
    for list in [d.get("/conversations"), phone.get("/v1/conversations")] {
        assert_eq!(list["conversations"], json!([]));
    }
    assert!(
        !d.root
            .path()
            .join(format!("data/happy-bot/conversations/{chat}.json"))
            .exists()
    );
    let ledger = fs::read_to_string(d.root.path().join("data/happy-bot/phones/requests.json"));
    assert!(!ledger.unwrap().contains(chat));
    // It can be continued until it is deleted.
    let turn = phone.post(
        "/v1/ask",
        json!({"request_id":"request-2","message":"More","temporary":true,"conversation_id":chat}),
    );
    let (peer, body) = request(&server);
    assert!(body.to_string().contains("Kept quiet"));
    assert_eq!(turn["conversation_id"], chat);
    // Removing the phone ends its turn and its connections.
    let mut stream = phone.stream(&events(&turn));
    let id = d.get("/phones")["phones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["connected"] == true)
        .unwrap()["id"]
        .clone();
    d.post("/phones/remove", json!({"id":id}), 200);
    assert!(stream.all(|(_, e)| e["type"] != "done"));
    let end = Instant::now() + Duration::from_secs(5);
    while d.get("/health")["active_turns"] != 0 {
        assert!(Instant::now() < end, "the removed phone's turn still runs");
        thread::sleep(Duration::from_millis(20));
    }
    drop(peer);
    assert!(phone.call("GET", "/v1/status", &Value::Null).is_err());
}

fn outbox(phone: &FakePhone) -> Vec<Value> {
    phone.get("/v1/outbox")["items"].as_array().unwrap().clone()
}
/// Waits until this many items wait for the phone.
fn outbox_until(phone: &FakePhone, count: usize) -> Vec<Value> {
    feed_until(phone, |s| s["outbox"].as_array().unwrap().len() == count);
    outbox(phone)
}

#[test]
fn news_waits_for_the_phone_across_a_restart_until_it_is_told() {
    let (server, mut d, phone) = chatting(json!({"approval_policy":"changes"}), json!({}));
    let home = d.root.path().join("home");
    for (name, value) in [
        ("endpoint", json!("http://push.example/a")),
        ("endpoint", json!("https://127.0.0.1/a")),
        ("key", json!("short")),
        ("kinds", json!("answer")),
    ] {
        let mut wish = json!({"kinds":["answer"],"endpoint":"https://push.invalid/a",
            "key":"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
            "auth":"BTBZMqHH6r4Tts7J_aSIgg"});
        wish[name] = value;
        let (status, refused) = phone.call("POST", "/v1/notify", &wish).unwrap();
        assert_eq!(
            (status, &refused["code"]),
            (400, &json!("invalid")),
            "{name}"
        );
    }
    // Nothing is kept for a phone that asked for nothing.
    let turn = send_ask(&phone, "request-0", "Hello");
    answer(request(&server).0, "Hi");
    phone.stream(&events(&turn)).last().unwrap();
    assert_eq!(outbox(&phone), Vec::<Value>::new());

    phone.post("/v1/notify", json!({"kinds":["answer","approval","alarm"]}));
    let turn = send_ask(&phone, "request-1", "make a file");
    let (mut peer, _) = request(&server);
    tool(
        &mut peer,
        "write_text_file",
        json!({"path":home.join("a.txt"),"mode":"create","content":"Hello"}),
    );
    let waiting = outbox_until(&phone, 1);
    assert_eq!(waiting[0]["kind"], "approval");
    let event = approval(&phone);
    assert_eq!(waiting[0]["data"]["approval"], event["id"]);
    // Answered at the computer: the notification has no purpose any more.
    d.post(
        "/approve",
        json!({"id":event["id"],"decision":"allow"}),
        200,
    );
    answer(request(&server).0, "The file is there.");
    phone.stream(&events(&turn)).last().unwrap();
    let waiting = outbox_until(&phone, 1);
    assert_eq!(waiting[0]["kind"], "answer");
    assert_eq!(waiting[0]["title"], "make a file");
    assert_eq!(waiting[0]["text"], "The file is there.");
    assert_eq!(
        waiting[0]["data"]["conversation_id"],
        turn["conversation_id"]
    );
    // Deleting the chat deletes what was going to be told about it.
    let chat = turn["conversation_id"].as_str().unwrap();
    d.post("/conversations/delete", json!({"id":chat}), 200);
    assert_eq!(outbox(&phone), Vec::<Value>::new());
    let turn = send_ask(&phone, "request-1b", "is it there?");
    answer(request(&server).0, "The file is there.");
    phone.stream(&events(&turn)).last().unwrap();
    // A temporary chat leaves no text behind, here or on the way.
    let quiet = phone.post(
        "/v1/ask",
        json!({"request_id":"request-2","message":"A secret","temporary":true}),
    );
    answer(request(&server).0, "Kept quiet");
    phone.stream(&events(&quiet)).last().unwrap();
    let waiting = outbox_until(&phone, 2);
    assert_eq!(waiting[1]["title"], "Your answer is ready");
    assert_eq!(waiting[1]["text"], "");
    let file = d.root.path().join("data/happy-bot/phones/outbox.json");
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let stored = fs::read_to_string(&file).unwrap();
    assert!(stored.contains("The file is there."));
    assert!(!stored.contains("secret") && !stored.contains("quiet"));

    // A reminder that came due while the computer was off. The desktop cannot show it,
    // and the phone hears of it all the same, once.
    fakes::program(d.root.path(), "notify-send", "exit 1");
    let action = d.get("/quick?scope=start&q=timer%2010m")["results"][0]["action"].clone();
    d.post("/quick/activate", json!({"action":action}), 200);
    d.stop();
    let queue = d.root.path().join("data/happy-bot/reminders.json");
    let mut entries: Value = serde_json::from_slice(&fs::read(&queue).unwrap()).unwrap();
    entries[0]["when"] = json!("2020-01-02T00:00:00Z");
    fs::write(queue, entries.to_string()).unwrap();
    let root = std::mem::replace(&mut d.root, tempfile::tempdir().unwrap());
    let d = start_again(root);
    phones_until(&d, |v| v["state"] == "on");
    let waiting = outbox_until(&phone, 2);
    assert_eq!(waiting[0]["text"], "The file is there.");
    assert!(waiting[1]["text"].as_str().unwrap().contains("Time is up"));
    let ids: Vec<_> = waiting.iter().map(|i| i["id"].clone()).collect();
    phone.post("/v1/outbox/done", json!({"ids":ids}));
    assert_eq!(outbox(&phone), Vec::<Value>::new());
}

#[test]
fn saved_chats_are_found_pinned_exported_and_deleted_from_the_phone() {
    let (server, d, phone) = chatting(json!({}), json!({}));
    let turn = send_ask(&phone, "request-1", "Name a lake");
    answer(request(&server).0, "**Bohinj**");
    phone.stream(&events(&turn)).last().unwrap();
    let chat = turn["conversation_id"].as_str().unwrap();
    let path = format!("/v1/conversations/{chat}");
    phone.post(&format!("{path}/pin"), json!({"pinned":true}));
    let list = phone.get("/v1/conversations")["conversations"].clone();
    assert_eq!(list[0]["title"], "Name a lake");
    assert_eq!(list[0]["pinned"], true);
    let text = phone.get(&format!("{path}/markdown"))["markdown"].to_string();
    assert!(text.contains("**Bohinj**"), "{text}");
    assert!(phone.get(&format!("/v1/context?conversation_id={chat}"))["ok"] == true);
    phone.post(&format!("{path}/delete"), json!({}));
    assert_eq!(phone.call("GET", &path, &Value::Null).unwrap().0, 404);
    assert_eq!(d.get("/conversations")["conversations"], json!([]));
    // The file with everything is made on the computer only.
    for path in ["/v1/conversations/export", "/v1/conversations/delete"] {
        assert_ne!(
            phone.call("POST", path, &json!({"all":true})).unwrap().0,
            200
        );
    }
}

/// Every field of the shared example, with a value of the same kind.
fn has_shape(actual: &Value, example: &Value, at: &str) {
    match example {
        Value::Null => assert!(actual.is_null() || !at.is_empty(), "{at}"),
        Value::Object(fields) => {
            for (name, value) in fields {
                let found = actual.get(name).unwrap_or(&Value::Null);
                has_shape(found, value, &format!("{at}.{name}"));
            }
        }
        Value::Array(items) => {
            let found = actual
                .as_array()
                .unwrap_or_else(|| panic!("{at}: {actual}"));
            if let (Some(found), Some(example)) = (found.first(), items.first()) {
                has_shape(found, example, at);
            }
        }
        _ => assert_eq!(
            std::mem::discriminant(actual),
            std::mem::discriminant(example),
            "{at}: {actual}"
        ),
    }
}

#[test]
fn real_events_match_the_shared_examples() {
    let (server, d, phone) = chatting(json!({"approval_policy":"changes"}), json!({}));
    let shared: Value = serde_json::from_str(include_str!("../link/events.json")).unwrap();
    let mut seen = vec![];
    let turn = send_ask(&phone, "request-1", "make a file");
    let (mut peer, _) = request(&server);
    let think = json!({"choices":[{"delta":{"reasoning_content":"Hm"}}]});
    write!(peer, "data: {think}\n\n").unwrap();
    let path = d.root.path().join("home/a.txt");
    tool(
        &mut peer,
        "write_text_file",
        json!({"path":path,"mode":"create","content":"Hello"}),
    );
    let event = approval(&phone);
    phone.post(
        &format!("/v1/approvals/{}", event["id"].as_str().unwrap()),
        json!({"decision":"allow"}),
    );
    let (mut peer, _) = request(&server);
    tool(
        &mut peer,
        "ask_user",
        json!({"question":"Which one?","choices":["This","That"]}),
    );
    seen.extend(phone.stream(&events(&turn)).map(|(_, e)| e));
    let turn = send_ask(&phone, "request-2", "Name a lake");
    answer(request(&server).0, "Bohinj");
    seen.extend(phone.stream(&events(&turn)).map(|(_, e)| e));
    let turn = send_ask(&phone, "request-3", "fail");
    drop(request(&server));
    seen.extend(phone.stream(&events(&turn)).map(|(_, e)| e));
    let chat = turn["conversation_id"].as_str().unwrap();
    let saved = phone.get(&format!("/v1/conversations/{chat}"));
    seen.extend(saved["events"].as_array().unwrap().clone());
    let mut kinds: Vec<_> = shared["events"].as_object().unwrap().keys().collect();
    for event in &seen {
        let kind = event["type"].as_str().unwrap();
        has_shape(event, &shared["events"][kind], kind);
        if let Some(card) = event["card"]["kind"].as_str() {
            has_shape(&event["card"], &shared["cards"][card], card);
        }
        kinds.retain(|k| *k != kind);
    }
    // Only a slow tool reports progress.
    assert_eq!(kinds, ["tool_progress"]);
}
