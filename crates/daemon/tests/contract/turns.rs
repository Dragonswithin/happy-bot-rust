//! End-to-end model fixtures. No dependency on a daemon or keys outside the test.
use super::*;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
};

fn mock() -> (TcpListener, TempDir, Value) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = json!({"models":{"bot":{"model":"small","provider":"openai_compatible","base_url":format!("http://{}/v1",listener.local_addr().unwrap()),"api_key":"Secret-Model-Key","input_price":2,"output_price":6,"context_window":16384}},"model_order":["bot"]});
    (listener, make_root(), config)
}
fn launch(root: TempDir, config: Value) -> Daemon {
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let d = Daemon::start(root);
    let status = d.get("/health");
    assert_eq!(status["status"], "idle", "{status}");
    d
}
fn request(listener: &TcpListener) -> (TcpStream, Value) {
    listener.set_nonblocking(true).unwrap();
    let start = Instant::now();
    let mut stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "model did not receive the request"
        );
        thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let mut reader = BufReader::new(&mut stream);
    let mut size = 0;
    let mut auth = false;
    for line in (&mut reader).lines() {
        let line = line.unwrap();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length: ") {
            size = value.parse::<usize>().unwrap();
        }
        if line.eq_ignore_ascii_case("Authorization: Bearer Secret-Model-Key") {
            auth = true;
        }
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body).unwrap();
    assert!(auth);
    assert!(!String::from_utf8_lossy(&body).contains("Secret-Model-Key"));
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    (stream, serde_json::from_slice(&body).unwrap())
}
fn answer(mut s: TcpStream, name: &str) {
    let row = json!({"choices":[{"delta":{"content":name},"finish_reason":"stop"}],"usage":{"prompt_tokens":50,"completion_tokens":10}});
    write!(s, "data: {row}\r\n\r\ndata: [DONE]\r\n\r\n").unwrap();
}
fn tool(s: &mut TcpStream, name: &str, args: Value) {
    let row = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_one","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]});
    write!(s, "data: {row}\n\ndata: [DONE]\n\n").unwrap();
}
fn ask(d: &Daemon, args: Value) -> impl Iterator<Item = Value> + use<> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(6)))
        .build()
        .into();
    let res = agent
        .post(format!("http://{}/ask", d.addr()))
        .header("Authorization", format!("Bearer {}", d.token))
        .header("Content-Type", "application/json")
        .send(args.to_string())
        .unwrap();
    assert_eq!(
        res.headers()["content-type"],
        "text/event-stream; charset=utf-8"
    );
    BufReader::new(res.into_body().into_reader())
        .lines()
        .filter_map(|row| {
            Some(serde_json::from_str::<Value>(row.unwrap().strip_prefix("data: ")?).unwrap())
        })
}
#[test]
fn private_failure_requires_permission_before_hosted_handoff() {
    let (server, root, mut config) = mock();
    config["models"]["Hosted"] = json!({"model":"paid","provider":"openai_compatible",
        "base_url":"https://example.invalid/v1","context_window":16384});
    config["model_order"] = json!(["bot", "Hosted"]);
    config["auto_rank_models"] = json!(false);
    let d = launch(root, config);
    let mut events = ask(&d, json!({"message":"private request"}));
    let (mut peer, _) = request(&server);
    write!(
        peer,
        "HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    drop(peer);
    let event = events.find(|e| e["type"] == "approval_required").unwrap();
    assert_eq!(event["tool"], "switch_to_hosted_model");
    assert_eq!(event["can_remember"], false);
    assert!(!event.to_string().contains("private request"));
    d.post("/approve", json!({"id":event["id"],"decision":"deny"}), 200);
    assert!(events.any(|e| e["type"] == "error" && e["code"] == "denied"));
}

#[test]
fn chunks_are_live_stop_is_independent_and_deleted_chats_stay_deleted() {
    let (server, root, c) = mock();
    let d = launch(root, c);
    let mut stream = ask(&d, json!({"message":"Answer slowly"}));
    let start = stream.next().unwrap();
    assert_eq!(start["type"], "start", "{start}");
    let id = &start["conversation_id"];
    let (mut peer, _) = request(&server);
    write!(
        peer,
        "data: {}\n\n",
        json!({"choices":[{"delta":{"content":"partial"}}]})
    )
    .unwrap();
    assert_eq!(
        stream.find(|v| v["type"] == "text_delta").unwrap()["text"],
        "partial"
    );
    assert_eq!(
        ask(&d, json!({"message":"new","conversation_id":id}))
            .next()
            .unwrap()["code"],
        "busy"
    );
    d.get("/quick?q=music");
    assert_eq!(
        d.post("/cancel", json!({"conversation_id":id}), 200)["cancelled"],
        true
    );
    assert_eq!(stream.last().unwrap()["stop"], "cancelled");
    let url = format!("/conversation?id={}", id.as_str().unwrap());
    let view = d.get(&url);
    assert!(view.get("messages").is_none());
    assert!(view["events"].to_string().contains("partial"));
    let mut stream = ask(&d, json!({"message":"continue","conversation_id":id}));
    assert_eq!(stream.next().unwrap()["conversation_id"], *id);
    d.post("/history/clear", json!({"kind":"conversations"}), 200);
    assert_eq!(stream.last().unwrap()["stop"], "cancelled");
    assert_eq!(d.get("/conversations")["conversations"], json!([]));
}
#[test]
fn charge_once_block_new_requests_over_cap_and_reopen_after_restart() {
    let (server, root, mut c) = mock();
    c["models"]["bot"]["monthly_cap"] = json!(0.00015);
    let mut d = launch(root, c);
    let mut stream = ask(&d, json!({"message":"What is the answer?"}));
    let id = stream.next().unwrap()["conversation_id"].clone();
    let (s, body) = request(&server);
    assert_eq!(body["messages"][1]["content"], "What is the answer?");
    answer(s, "forty-two");
    let done = stream.last().unwrap();
    assert_eq!(done["usage"]["requests"], 1, "{done}");
    assert_eq!(done["cost"], json!(0.00016));
    assert_eq!(d.get("/spend")["models"]["bot"]["output_tokens"], 10);
    d.post("/conversations/pin", json!({"id":id,"pinned":true}), 200);
    let markdown = d.root.path().join("answer.md");
    d.post(
        "/conversations/export",
        json!({"id":id,"path":markdown}),
        200,
    );
    assert!(
        fs::read_to_string(markdown)
            .unwrap()
            .ends_with("## Happy Bot\n\nforty-two\n")
    );
    let record = d
        .root
        .path()
        .join("data/happy-bot/conversations")
        .join(format!("{}.json", id.as_str().unwrap()));
    assert_eq!(
        fs::metadata(record).unwrap().permissions().mode() & 0o777,
        0o600
    );
    d.stop();
    let old = std::mem::replace(&mut d.root, make_root());
    let fresh = Daemon::start(old);
    assert_eq!(
        fresh.get("/conversations")["conversations"][0]["pinned"],
        true
    );
    fresh.post("/history/clear", json!({"kind":"usage"}), 200);
    assert_eq!(
        ask(&fresh, json!({"message":"ask again"})).next().unwrap()["code"],
        "budget"
    );
}
#[test]
fn approvals_happen_once_and_read_only_preview_cannot_modify_settings() {
    let (server, root, c) = mock();
    let d = launch(root, c);
    let mut stream = ask(&d, json!({"message":"remember teal"}));
    let (mut s, _) = request(&server);
    tool(&mut s, "remember", json!({"fact":"My favorite is teal"}));
    let event = stream.find(|v| v["type"] == "approval_required").unwrap();
    assert_eq!(event["can_remember"], false);
    let consent = json!({"id":event["id"],"decision":"allow","remember":true});
    d.post("/approve", consent.clone(), 200);
    d.post("/approve", consent, 404);
    let (s, body) = request(&server);
    assert!(
        body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("My favorite is teal")
    );
    answer(s, "Saved");
    assert_eq!(stream.last().unwrap()["actions"][0]["outcome"], "done");
    let mut stream = ask(
        &d,
        json!({"message":"preview","dry_run":true,"ephemeral":true}),
    );
    let first = stream.next().unwrap();
    assert!(
        !first["tools"]
            .as_array()
            .unwrap()
            .contains(&json!("forget"))
    );
    let (mut s, _) = request(&server);
    tool(&mut s, "forget", json!({"about":"teal"}));
    assert_eq!(
        stream.find(|v| v["type"] == "tool_result").unwrap()["ok"],
        false
    );
    let (s, _) = request(&server);
    answer(s, "Preview only");
    assert_eq!(stream.last().unwrap()["stop"], "answered");
    assert_eq!(d.get("/memory")["facts"][0]["text"], "My favorite is teal");
    assert_eq!(
        d.get("/conversations")["conversations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
#[test]
fn attachment_is_bound_to_preview_and_never_archived() {
    let (server, root, c) = mock();
    let file = root.path().join("sample.txt");
    fs::write(&file, "Original contents").unwrap();
    let d = launch(root, c);
    let preview = d.post("/attachments/preview", json!({"paths":[file]}), 200);
    let args = json!({"message":"Summarize this","attachments":[file],"attachment_digests":[preview["items"][0]["digest"]]});
    fs::write(&file, "different").unwrap();
    assert_eq!(ask(&d, args.clone()).next().unwrap()["code"], "attachment");
    fs::write(&file, "Original contents").unwrap();
    let mut stream = ask(&d, args);
    let id = stream.next().unwrap()["conversation_id"].clone();
    let (s, body) = request(&server);
    assert!(body.to_string().contains("Original contents"));
    answer(s, "Summary");
    assert_eq!(stream.last().unwrap()["stop"], "answered");
    let record = d
        .root
        .path()
        .join("data/happy-bot/conversations")
        .join(format!("{}.json", id.as_str().unwrap()));
    assert!(
        !fs::read_to_string(record)
            .unwrap()
            .contains("Original contents")
    );
}
#[test]
fn local_only_and_provider_secrets_are_checked_before_model_io() {
    let (_server, root, mut c) = mock();
    c["agent"] = json!({"local_only":true});
    c["models"]["bot"]["base_url"] = json!("https://online.invalid/v1");
    let d = launch(root, c);
    assert_eq!(
        ask(&d, json!({"message":"hi"})).next().unwrap()["code"],
        "local_only"
    );
    assert_eq!(
        ask(&d, json!({"message":"Secret-Model-Key"}))
            .next()
            .unwrap()["code"],
        "private"
    );
}
#[test]
fn quick_titles_track_replaced_deleted_and_invalid_chats() {
    let (_, root, _) = mock();
    let d = Daemon::start(root);
    let folder = d.root.path().join("data/happy-bot/conversations");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("myid.json");
    let write = |title: &str| {
        let tmp = folder.join("new");
        fs::write(&tmp,json!({"version":1,"id":"myid","title":title,"created":12,"updated":4000000000u64,"events":[],"messages":[]}).to_string()).unwrap();
        fs::rename(tmp, &file).unwrap();
    };
    write("First title");
    assert_eq!(
        d.get("/conversations")["conversations"][0]["title"],
        "First title"
    );
    write("Other title");
    assert_eq!(
        d.get("/quick?q=Other%20title")["results"][0]["action"]["type"],
        "conversation"
    );
    fs::write(&file, "{}").unwrap();
    assert_eq!(d.get("/conversations")["conversations"], json!([]));
    write("Third title");
    assert_eq!(
        d.get("/conversations")["conversations"][0]["title"],
        "Third title"
    );
    fs::remove_file(file).unwrap();
    assert_eq!(d.get("/conversations")["conversations"], json!([]));
}
