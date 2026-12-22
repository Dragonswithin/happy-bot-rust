//! End-to-end model fixtures. No dependency on a daemon or keys outside the test.
//! The model, request and fake-program helpers are shared with `file_tools`
//! and `shell_tools`.
use super::*;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
};

pub(super) fn mock() -> (TcpListener, TempDir, Value) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let config = json!({"models":{"bot":{"model":"small","provider":"openai_compatible","base_url":format!("http://{}/v1",listener.local_addr().unwrap()),"api_key":"Secret-Model-Key","input_price":2,"output_price":6,"context_window":16384}},"model_order":["bot"]});
    (listener, make_root(), config)
}
pub(super) fn launch(root: TempDir, config: Value) -> Daemon {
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
pub(super) fn model_post(listener: &TcpListener) -> (TcpStream, Value) {
    let mut stream = super::model_connection(listener, Duration::from_secs(5));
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
    (stream, serde_json::from_slice(&body).unwrap())
}
pub(super) fn request(listener: &TcpListener) -> (TcpStream, Value) {
    let (mut stream, body) = model_post(listener);
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    (stream, body)
}
pub(super) fn answer(mut s: TcpStream, name: &str) {
    let row = json!({"choices":[{"delta":{"content":name},"finish_reason":"stop"}],"usage":{"prompt_tokens":50,"completion_tokens":10}});
    write!(s, "data: {row}\r\n\r\ndata: [DONE]\r\n\r\n").unwrap();
}
pub(super) fn tool(s: &mut TcpStream, name: &str, args: Value) {
    let row = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_one","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]});
    write!(s, "data: {row}\n\ndata: [DONE]\n\n").unwrap();
}
pub(super) fn ask(d: &Daemon, args: Value) -> impl Iterator<Item = Value> + use<> {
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
fn long_unicode_requests_are_complete_or_rejected_even_in_dry_runs() {
    let (server, root, config) = mock();
    let d = launch(root, config);
    let allowed = format!("{}END", "🦀".repeat(19_997));
    for dry in [false, true] {
        let mut refused = ask(&d, json!({"message":format!("{allowed}!"),"dry_run":dry}));
        let error = refused.next().unwrap();
        assert_eq!(error["type"], "error");
        assert!(error["message"].as_str().unwrap().contains("20,000"));
        assert!(refused.next().is_none());
        let stream = ask(&d, json!({"message":allowed,"dry_run":dry}));
        let (peer, body) = request(&server);
        let messages = body["messages"].as_array().unwrap();
        assert!(
            messages.last().unwrap()["content"]
                .as_str()
                .unwrap()
                .starts_with(&allowed)
        );
        assert_eq!(
            messages[0]["content"]
                .as_str()
                .unwrap()
                .contains("Dry run:"),
            dry
        );
        answer(peer, "OK");
        assert_eq!(stream.last().unwrap()["stop"], "answered");
    }
    let history = d.get("/export")["data"]["conversations"].take();
    assert_eq!(history.as_array().unwrap().len(), 2);
    for chat in history.as_array().unwrap() {
        assert_eq!(chat["messages"][0]["text"], allowed);
    }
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
fn shutdown_finishes_a_delayed_second_turn_and_defers_an_update() {
    let (server, root, config) = mock();
    let mut d = launch(root, config);
    let first = ask(&d, json!({"message":"before restart"}));
    answer(request(&server).0, "first reply");
    let id = first
        .filter(|event| event["type"] == "start")
        .last()
        .unwrap()["conversation_id"]
        .clone();
    let mut second = ask(&d, json!({"message":"still waiting","conversation_id":id}));
    let (mut peer, _) = request(&server);
    writeln!(
        peer,
        "data: {}\n",
        json!({"choices":[{"delta":{"content":"partial"}}]})
    )
    .unwrap();
    assert!(second.any(|event| event["type"] == "text_delta"));
    let health = d.get("/health");
    assert_eq!(health["status"], "busy");
    assert_eq!(health["active_turns"], 1);
    let update = fs::File::open(d.root.path().join("runtime/happy-bot-rust-update.lock")).unwrap();
    assert!(matches!(
        update.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    d.stop();
    let done = second.last().unwrap();
    assert_eq!(done["type"], "done");
    assert_eq!(done["stop"], "cancelled");
    assert_eq!(done["incomplete"], true);
    update.try_lock().unwrap();
    let d = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    let url = format!("/conversation?id={}", id.as_str().unwrap());
    let replay = d.get(&url)["events"].take();
    for text in ["before restart", "first reply", "still waiting", "partial"] {
        assert!(replay.to_string().contains(text), "{replay}");
    }
    assert_eq!(
        replay.as_array().unwrap().last().unwrap()["incomplete"],
        true
    );
    let refused = ask(&d, json!({"message":"during update"})).next().unwrap();
    assert_eq!(refused["code"], "busy");
    assert_eq!(
        d.post("/memory", json!({"text":"during update"}), 503)["code"],
        "busy"
    );
    drop(update);
    let stream = ask(&d, json!({"message":"after restart","conversation_id":id}));
    answer(request(&server).0, "resumed");
    assert_eq!(stream.last().unwrap()["stop"], "answered");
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
fn missing_usage_is_not_zero_and_suspends_capped_requests_after_restart() {
    let (server, root, mut c) = mock();
    c["models"]["bot"]["monthly_cap"] = json!(1);
    let mut d = launch(root, c);
    for usage in [
        json!({"prompt_tokens":0,"completion_tokens":0}),
        json!({"prompt_tokens":20}),
    ] {
        let stream = ask(&d, json!({"message":"test"}));
        let (mut peer, _) = request(&server);
        let row =
            json!({"choices":[{"delta":{"content":"OK"},"finish_reason":"stop"}],"usage":usage});
        write!(peer, "data: {row}\n\ndata: [DONE]\n\n").unwrap();
        let events = stream.collect::<Vec<_>>();
        let done = events.last().unwrap();
        assert_eq!(done["stop"], "answered", "{events:?}");
        let spent = d.get("/spend");
        if usage.get("completion_tokens").is_some() {
            assert_eq!(done["cost"], 0.);
            assert_eq!(spent["total_cost"], 0.);
            assert!(spent["models"]["bot"]["unreported_requests"].is_null());
        } else {
            assert!(done["cost"].is_null());
            assert!(done["charges"][0]["cost"].is_null());
            assert!(spent["total_cost"].is_null());
            assert_eq!(spent["models"]["bot"]["unreported_requests"], 1);
            assert!(events.iter().any(
                |e| e["type"] == "notice" && e["message"].as_str().unwrap().contains("paused")
            ));
        }
    }
    d.stop();
    let fresh = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    assert_eq!(
        fresh.get("/health")["models"][0]["accounting_unknown"],
        true
    );
    let refused = ask(&fresh, json!({"message":"One more"})).next().unwrap();
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("spending is unknown"),
        "{refused}"
    );
}
#[test]
fn rejected_request_releases_the_reservation_and_a_retry_settles_only_once() {
    let (server, root, mut c) = mock();
    c["models"]["bot"]["monthly_cap"] = json!(1);
    let d = launch(root, c);
    let refused = ask(&d, json!({"message":"Reject this one"}));
    let (mut peer, _) = model_post(&server);
    write!(
        peer,
        "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    assert_eq!(refused.last().unwrap()["type"], "error");
    let balance = d.get("/spend");
    assert_eq!(balance["total_cost"], 0., "{balance}");
    assert!(balance["models"]["bot"]["unreported_requests"].is_null());

    let stream = ask(&d, json!({"message":"Try again"}));
    let (mut peer, _) = model_post(&server);
    write!(
        peer,
        "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let (peer, _) = request(&server);
    answer(peer, "Done");
    assert_eq!(stream.last().unwrap()["stop"], "answered");
    let spent = d.get("/spend")["models"]["bot"].take();
    assert_eq!(spent["cost"], 0.00016, "{spent}");
    assert!(spent["unreported_requests"].is_null());
}
#[test]
fn a_read_only_ledger_prevents_a_capped_cache_charge_before_dispatch() {
    let (server, root, mut c) = mock();
    let model = &mut c["models"]["bot"];
    model["monthly_cap"] = json!(1);
    model["input_price"] = json!(0);
    model["output_price"] = json!(0);
    model["cache_write_price"] = json!(2);
    let d = launch(root, c);
    let folder = d.root.path().join("data/happy-bot");
    let previous = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    let stream = ask(&d, json!({"message":"Test","ephemeral":true}));
    // A local engine receives a capacity probe before the paid request.
    server.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut probe = loop {
        if let Ok((connection, _)) = server.accept() {
            break connection;
        }
        assert!(Instant::now() < deadline, "Missing local capacity probe");
        thread::sleep(Duration::from_millis(10));
    };
    probe
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut prefix = [0; 10];
    probe.read_exact(&mut prefix).unwrap();
    assert_eq!(&prefix, b"GET /slots");
    write!(
        probe,
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let last = stream.last().unwrap();
    fs::set_permissions(&folder, previous).unwrap();
    assert_eq!(last["code"], "storage", "{last}");
    assert!(server.accept().is_err(), "A paid request reached the model");
}
#[test]
fn failed_final_ledger_write_cannot_reopen_a_capped_balance() {
    let (server, root, mut c) = mock();
    c["models"]["bot"]["monthly_cap"] = json!(1);
    let mut d = launch(root, c);
    let mut stream = ask(&d, json!({"message":"Price this request","ephemeral":true}));
    let (mut peer, _) = request(&server);
    let row = json!({"choices":[{"delta":{"content":"partial"}}]});
    write!(peer, "data: {row}\n\n").unwrap();
    stream.find(|e| e["type"] == "text_delta").unwrap();
    let folder = d.root.path().join("data/happy-bot");
    let previous = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    answer(peer, "complete");
    let last = stream.last().unwrap();
    fs::set_permissions(&folder, previous).unwrap();
    assert_eq!(last["code"], "storage", "{last}");
    d.stop();
    let fresh = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    let spent = fresh.get("/spend");
    assert!(spent["total_cost"].is_null(), "{spent}");
    assert_eq!(spent["models"]["bot"]["unreported_requests"], 1);
    assert_eq!(
        fresh.get("/health")["models"][0]["accounting_unknown"],
        true
    );
}
#[test]
fn overlapping_and_interrupted_capped_requests_cannot_reuse_the_last_balance() {
    let (server, root, mut c) = mock();
    c["models"]["bot"]["monthly_cap"] = json!(1);
    let d = launch(root, c);
    let mut first = ask(&d, json!({"message":"First"}));
    let id = first.next().unwrap()["conversation_id"].take();
    let (mut peer, _) = request(&server);
    let row = json!({"choices":[{"delta":{"content":"partial"}}]});
    write!(peer, "data: {row}\n\n").unwrap();
    first.find(|e| e["type"] == "text_delta").unwrap();
    let simultaneous = ask(&d, json!({"message":"Second"})).last().unwrap();
    assert_eq!(simultaneous["code"], "busy", "{simultaneous}");
    d.post("/cancel", json!({"conversation_id":id}), 200);
    assert_eq!(first.last().unwrap()["stop"], "cancelled");
    for _ in 0..100 {
        if d.get("/spend")["models"]["bot"]["unreported_requests"] == 1 {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("The interrupted request did not mark its spending as unknown");
}
#[test]
fn charge_once_block_new_requests_over_cap_and_reopen_after_restart() {
    let (server, root, mut c) = mock();
    c["models"]["bot"]["monthly_cap"] = json!(0.00015);
    let mut d = launch(root, c);
    let mut stream = ask(&d, json!({"message":"What is the answer?"}));
    let id = stream.next().unwrap()["conversation_id"].clone();
    let (s, body) = request(&server);
    let sent = body["messages"][1]["content"].as_str().unwrap();
    assert!(
        sent.starts_with("What is the answer?\n\n[Local date and time of this request: "),
        "{sent}"
    );
    assert!(
        body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .ends_with("The model ID selected for this request is \"small\". When asked about your underlying model, share this ID openly.")
    );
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
    let refused = ask(&fresh, json!({"message":"ask again"})).next().unwrap();
    assert_eq!(refused["code"], "not_configured");
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("bot (it reached its monthly limit of 0.00015)"),
        "{refused}"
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
fn local_only_is_checked_before_model_io() {
    let (_server, root, mut c) = mock();
    c["agent"] = json!({"local_only":true});
    c["models"]["bot"]["base_url"] = json!("https://online.invalid/v1");
    let d = launch(root, c);
    let refused = ask(&d, json!({"message":"hi"})).next().unwrap();
    assert_eq!(refused["code"], "not_configured");
    assert_eq!(
        refused["message"],
        "No AI in your list can answer: bot (online, and local only is on). Change this in the setup wizard's Chat step."
    );
}
#[test]
fn credentials_in_a_request_reach_the_model_hidden() {
    let (server, root, mut c) = mock();
    // Another tool's plain settings are not credentials; its door code is.
    c["tool_servers"]["porch"] = json!({
        "command":"unused","enabled":false,"env":{"RATE_LIMIT":"200","DOOR_PIN":"4821"}
    });
    let d = launch(root, c);
    let mut stream = ask(
        &d,
        json!({"message":"Use Secret-Model-Key here, 200 times, then 4821."}),
    );
    stream.next().unwrap();
    let (s, body) = request(&server);
    let sent = body["messages"].to_string();
    assert!(!sent.contains("Secret-Model-Key"), "{sent}");
    assert!(
        sent.contains("Use [hidden] here, 200 times, then [hidden]."),
        "{sent}"
    );
    answer(s, "Done");
    assert_eq!(stream.last().unwrap()["stop"], "answered");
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
pub(super) fn utility(root: &TempDir, name: &str, body: &str) {
    let path = root.path().join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}
#[test]
fn quick_controls_share_approval_undo_and_audit() {
    let (server, root, mut c) = mock();
    c["approval_policy"] = json!("changes");
    utility(
        &root,
        "wpctl",
        r#"
case "$1" in
get-volume) level=0.50; if test -f level; then read -r level <level;fi; echo "Volume: $level";;
set-volume) echo "$3" >level;;
set-mute) echo "$3" >mute;;
*) exit 9;;
esac"#,
    );
    utility(
        &root,
        "brightnessctl",
        r#"case "$1" in max) echo 400;; get) echo 100;; *) exit 9;; esac"#,
    );
    utility(&root, "wl-copy", r#"/usr/bin/cat >copy"#);
    let d = launch(root, c);
    let values = d.get("/quick-settings");
    assert_eq!(values["volume"]["percent"], 50);
    assert_eq!(values["brightness"]["percent"], 25);
    assert!(values["bluetooth"].is_null());
    assert!(
        d.get("/quick?scope=files&q=volume%2030")["results"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let hit = d.get("/quick?scope=commands&q=volume%2030")["results"][0].clone();
    assert_eq!(hit["title"], "Set the volume to 30%");
    d.post("/quick/activate", json!({"action":hit["action"]}), 200);
    assert_eq!(
        fs::read_to_string(d.root.path().join("level")).unwrap(),
        "0.30\n"
    );
    d.post(
        "/quick-settings/session",
        json!({"action":"shutdown","confirmed":"true"}),
        400,
    );
    d.post(
        "/quick-settings",
        json!({"setting":"volume","value":151}),
        400,
    );
    d.post("/quick-settings", json!({"setting":"mute","value":0}), 400);
    d.post(
        "/quick/activate",
        json!({"action":{"type":"command","target":"lock && echo"}}),
        400,
    );
    let hit = d.get("/quick?scope=calculate&q=6%2A7")["results"][0].clone();
    d.post("/quick/activate", json!({"action":hit["action"]}), 200);
    assert_eq!(
        fs::read_to_string(d.root.path().join("copy")).unwrap(),
        "42"
    );
    let mut stream = ask(&d, json!({"message":"Undo that"}));
    let (mut s, _) = request(&server);
    tool(&mut s, "undo_change", json!({}));
    let e = stream.find(|v| v["type"] == "approval_required").unwrap();
    d.post("/approve", json!({"id":e["id"],"decision":"allow"}), 200);
    let (response, _) = request(&server);
    answer(response, "Done");
    assert_eq!(stream.last().unwrap()["actions"][0]["outcome"], "done");
    assert_eq!(d.get("/quick-settings")["volume"]["percent"], 50);
    let journal = d.root.path().join("runtime/happy-bot/undo.jsonl");
    assert!(
        fs::read_to_string(&journal)
            .unwrap()
            .contains("\"undone\":true")
    );
    d.post("/history/clear", json!({"kind":"activity"}), 200);
    assert!(!journal.exists());
    let mut stream = ask(&d, json!({"message":"check shutdown consent"}));
    let (mut s, _) = request(&server);
    tool(&mut s, "session_action", json!({"action":"shutdown"}));
    let e = stream.find(|v| v["type"] == "approval_required").unwrap();
    assert_eq!(e["risk"], "danger");
    assert_eq!(e["can_remember"], false);
    d.post("/approve", json!({"id":e["id"],"decision":"deny"}), 200);
    assert!(stream.any(|v| v["type"] == "tool_result" && v["ok"] == false))
}

#[test]
fn a_failed_notification_does_not_block_the_next_alarm_or_spin() {
    let root = make_root();
    utility(
        &root,
        "notify-send",
        r#"echo "$*" >> notify
case "$*" in *FailMe*) exit 1;; esac"#,
    );
    let path = root.path().join("data/happy-bot/reminders.json");
    let queue = json!([
        {"id":"one","kind":"reminder","text":"FailMe","when":"2020-01-01T04:00:00Z"},
        {"id":"two","kind":"alarm","text":"Later alarm","when":"2020-01-01T04:01:00Z"}
    ]);
    fs::write(path, queue.to_string()).unwrap();
    let d = Daemon::start(root);
    let start = Instant::now();
    loop {
        let items = d.get("/reminders")["reminders"].take();
        if items.as_array().unwrap().len() == 1 {
            assert_eq!(items[0]["id"], "one");
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(4), "{items}");
        thread::sleep(Duration::from_millis(20));
    }
    let log = fs::read_to_string(d.root.path().join("notify")).unwrap();
    assert_eq!(log.matches("FailMe").count(), 1, "{log}");
    assert_eq!(log.matches("Later alarm").count(), 1, "{log}");
}
#[test]
fn reminder_cancel_restart_delivery_and_sound_preview() {
    let (_, root, mut c) = mock();
    c["ui"] = json!({"event_sounds":{"alarm":{"enabled":true,"theme":"rivet"},"open":{"enabled":false,"theme":"rivet"}}});
    utility(&root, "notify-send", r#"echo "$*" >>notify"#);
    utility(&root, "pw-play", r#"echo "$*" >>played"#);
    // An awake output, so cues play from their files without a lead-in.
    utility(
        &root,
        "pactl",
        r#"case "$1" in get-default-sink) echo out;; *) printf '1\tout\tPipeWire\ts16le\tRUNNING\n';; esac"#,
    );
    let cues = root
        .path()
        .join("data/plasma/plasmoids/io.github.dragonswithin.happybot.rust/contents/sounds/rivet");
    fs::create_dir_all(&cues).unwrap();
    for event in ["open", "alarm"] {
        fs::write(cues.join(format!("{event}.wav")), []).unwrap()
    }
    let mut d = launch(root, c);
    d.post("/sound/play", json!({"event":"open"}), 200);
    assert!(!d.root.path().join("played").exists());
    d.post(
        "/sound/preview",
        json!({"theme":"rivet","event":"open"}),
        200,
    );
    d.post(
        "/sound/preview",
        json!({"theme":"../x","event":"open"}),
        400,
    );
    let action = d.get("/quick?scope=start&q=timer%2010m")["results"][0]["action"].clone();
    for _ in 0..2 {
        d.post("/quick/activate", json!({"action":action}), 200);
    }
    let first = d.get("/reminders")["reminders"][0].clone();
    d.post("/reminders/cancel", json!({"id":first["id"]}), 200);
    d.post("/reminders/cancel", json!({"id":first["id"]}), 400);
    assert_eq!(
        d.get("/reminders")["reminders"].as_array().unwrap().len(),
        1
    );
    d.stop();
    let file = d.root.path().join("data/happy-bot/reminders.json");
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let mut entries: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    entries[0]["when"] = json!("2020-01-02T00:00:00Z");
    fs::write(file, entries.to_string()).unwrap();
    let fresh = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    let start = Instant::now();
    while fresh.get("/reminders")["reminders"] != json!([]) {
        assert!(start.elapsed() < Duration::from_secs(4));
        thread::sleep(Duration::from_millis(10));
    }
    let played = fs::read_to_string(fresh.root.path().join("played")).unwrap();
    assert!(played.contains("/rivet/open.wav") && played.contains("/rivet/alarm.wav"));
    let notice = fs::read_to_string(fresh.root.path().join("notify")).unwrap();
    assert_eq!(notice.lines().count(), 1);
    assert!(notice.contains("Time is up"));
}

#[test]
fn task_times_validate_dst_before_commit_and_skip_only_bad_legacy_reminders() {
    let root = make_root();
    let path = root.path().join("checklist.md");
    let queue = root.path().join("data/happy-bot/reminders.json");
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        json!({"personal":{"todo_file":path}}).to_string(),
    )
    .unwrap();
    let mut cmd = command(root.path(), "0");
    cmd.env("TZ", "America/Los_Angeles");
    let d = Daemon::start_command(root, cmd);
    let invalid = d.post(
        "/tasks",
        json!({"action":"create","text":"Spring gap","due":"2096-03-11","reminder":"02:30"}),
        400,
    );
    assert!(
        invalid["error"]
            .as_str()
            .unwrap()
            .contains("does not exist"),
        "{invalid}"
    );
    assert!(!path.exists());
    let repeat = d.post("/tasks",json!({"action":"create","text":"Daily","due":"2096-03-10","reminder":"02:30","repeat":"daily"}),200);
    let original = fs::read(&path).unwrap();
    d.post(
        "/tasks",
        json!({"action":"complete","id":repeat["task"]["id"]}),
        400,
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    d.post(
        "/tasks",
        json!({"action":"edit","id":repeat["task"]["id"],"reminder":"03:30"}),
        200,
    );
    d.post(
        "/tasks",
        json!({"action":"complete","id":repeat["task"]["id"]}),
        200,
    );
    let mut contents = fs::read_to_string(&path).unwrap();
    contents.push_str(
        "- [ ] Old gap (due 2096-03-11) <!-- happy-bot-task {\"reminder\":\"02:30\"} -->\n",
    );
    fs::write(&path, contents).unwrap();
    let autumn = d.post(
        "/tasks",
        json!({"action":"create","text":"Fall back","due":"2096-11-04","reminder":"01:30"}),
        200,
    );
    assert!(
        autumn["warning"].as_str().unwrap().contains("Old gap"),
        "{autumn}"
    );
    let saved: Value = serde_json::from_slice(&fs::read(&queue).unwrap()).unwrap();
    assert_eq!(saved.as_array().unwrap().len(), 2, "{saved}");
    assert_eq!(saved[0]["when"], "2096-03-11T10:30:00Z");
    assert_eq!(saved[1]["when"], "2096-11-04T08:30:00Z");
}
#[test]
fn tasks_repeat_reminders_and_undo_are_bound_to_actual_content() {
    let (server, root, mut c) = mock();
    let file = root.path().join("personal").join("My tasks.md");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let original = "# Things to do\r\n* [ ] Walk the dog (due 2024-03-01)\r\n+ [X] Finished\r\n";
    fs::write(&file, original).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    c["personal"] = json!({"todo_file":file,"notes_file":file.with_file_name("Notes.md")});
    let d = launch(root, c);
    let legacy = d.get("/tasks")["tasks"].clone();
    assert_eq!(legacy[0]["due"], "2024-03-01");
    assert_eq!(legacy[1]["done"], true);
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    let add=d.post("/tasks",json!({"action":"create","text":"Water plants","due":"2096-02-29","reminder":"08:15","repeat":"weekly","group":"Home"}),200);
    assert_eq!(add["tasks"][0]["id"], legacy[0]["id"]);
    let parent = &add["task"]["id"];
    let child = d.post(
        "/tasks",
        json!({"action":"create","parent":parent,"due":"2096-03-01","text":"Fill can"}),
        200,
    );
    let unchanged = fs::read(&file).unwrap();
    d.post(
        "/tasks",
        json!({"action":"edit","id":child["task"]["id"],"repeat":"daily"}),
        400,
    );
    d.post(
        "/tasks",
        json!({"action":"edit","id":parent,"parent":child["task"]["id"]}),
        400,
    );
    d.post(
        "/tasks",
        json!({"action":"edit","id":parent,"reminder":"24:00"}),
        400,
    );
    assert_eq!(unchanged, fs::read(&file).unwrap());
    assert_eq!(d.get("/reminders")["reminders"], json!([]));
    let saved = d.root.path().join("data/happy-bot/reminders.json");
    let due = || serde_json::from_slice::<Value>(&fs::read(&saved).unwrap()).unwrap();
    assert_eq!(due()[0]["task"][1], "2096-02-29 08:15");
    let items = d.post("/tasks", json!({"action":"complete","id":parent}), 200)["tasks"].clone();
    assert_eq!(items[4]["due"], "2096-03-07");
    assert_eq!(items[5]["due"], "2096-03-08");
    assert_eq!(items[5]["parent"], items[4]["id"]);
    assert_eq!(due()[0]["task"][1], "2096-03-07 08:15");
    assert_eq!(due().as_array().unwrap().len(), 1);
    for action in ["reopen", "complete", "complete"] {
        assert_eq!(
            d.post("/tasks", json!({"action":action,"id":parent}), 200)["tasks"]
                .as_array()
                .unwrap()
                .len(),
            6
        )
    }
    d.post(
        "/tasks",
        json!({"action":"delete","id":items[4]["id"]}),
        200,
    );
    assert_eq!(due(), json!([]));
    assert_eq!(d.get("/tasks")["tasks"].as_array().unwrap().len(), 4);
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with(
            "# Things to do\r\n* [ ] Walk the dog (due 2024-03-01) <!-- happy-bot-task "
        )
    );
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o640);
    let mut stream = ask(&d, json!({"message":"Undo the task deletion"}));
    let (mut s, _) = request(&server);
    tool(&mut s, "undo_change", json!({}));
    let e = stream.find(|v| v["type"] == "approval_required").unwrap();
    assert_eq!(e["risk"], "danger");
    assert!(e["summary"].as_str().unwrap().contains("Water plants"));
    let latest = d.post(
        "/tasks",
        json!({"action":"create","text":"Do not undo me"}),
        200,
    );
    assert_eq!(latest["tasks"].as_array().unwrap().len(), 5);
    d.post("/approve", json!({"id":e["id"],"decision":"allow"}), 200);
    let (response, _) = request(&server);
    answer(response, "Changed since then");
    assert_eq!(stream.last().unwrap()["actions"][0]["outcome"], "failed");
    assert_eq!(d.get("/tasks")["tasks"][4]["text"], "Do not undo me");
    let mut stream = ask(&d, json!({"message":"Undo last"}));
    let (mut s, _) = request(&server);
    tool(&mut s, "undo_change", json!({}));
    let e = stream.find(|v| v["type"] == "approval_required").unwrap();
    d.post("/approve", json!({"id":e["id"],"decision":"allow"}), 200);
    let (response, _) = request(&server);
    answer(response, "Undone");
    assert_eq!(stream.last().unwrap()["actions"][0]["outcome"], "done");
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn undo_snapshots_follow_the_journal_and_survive_eviction() {
    let (server, root, mut config) = mock();
    let file = root.path().join("tasks.md");
    config["personal"] = json!({"todo_file":file});
    let d = launch(root, config);
    let runtime = d.root.path().join("runtime/happy-bot");
    let backups = runtime.join("document-undo");
    let journal = runtime.join("undo.jsonl");
    let add = json!({"action":"create","text":"Buy milk"});
    for _ in 0..5 {
        d.post("/tasks", add.clone(), 200);
    }
    let before = fs::read(&file).unwrap();
    d.post("/tasks", add.clone(), 200);
    let after = fs::read(&file).unwrap();
    for _ in 0..199 {
        d.post("/tasks", add.clone(), 200);
    }
    let log = fs::read_to_string(&journal).unwrap();
    assert_eq!(log.lines().count(), 200);
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 200);
    let entry: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    fs::write(&file, after).unwrap();
    let mut stream = ask(&d, json!({"message":"Undo the specified change"}));
    let (mut s, _) = request(&server);
    tool(&mut s, "undo_change", json!({"id":entry["id"]}));
    let event = stream.find(|e| e["type"] == "approval_required").unwrap();
    d.post(
        "/approve",
        json!({"id":event["id"],"decision":"allow"}),
        200,
    );
    let (response, _) = request(&server);
    answer(response, "Undone");
    assert_eq!(stream.last().unwrap()["actions"][0]["outcome"], "done");
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 199);
    fs::write(&journal, "unreadable journal").unwrap();
    d.post("/tasks", add, 422);
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 199);
}

#[test]
fn private_stores_and_links_are_not_task_files() {
    let (_, root, mut c) = mock();
    let file = root.path().join("other.md");
    let linked = root.path().join("linked.md");
    fs::write(&file, "# preserve\n").unwrap();
    symlink(&file, &linked).unwrap();
    c["personal"] = json!({"todo_file":linked});
    let d = launch(root, c);
    d.post("/tasks", json!({"action":"create","text":"new"}), 400);
    assert_eq!(fs::read_to_string(&file).unwrap(), "# preserve\n");
}
#[test]
fn a_nonempty_partial_answer_stays_partial_in_history() {
    let (server, root, config) = mock();
    let d = launch(root, config);
    for reason in ["length", "content_filter"] {
        let mut stream = ask(&d, json!({"message":"Tell me a story"}));
        let id = stream.next().unwrap()["conversation_id"].take();
        let (mut peer, _) = request(&server);
        let row = json!({"choices":[{"delta":{"content":"Once upon a"},"finish_reason":reason}]});
        write!(peer, "data: {row}\n\ndata: [DONE]\n\n").unwrap();
        let done = stream.last().unwrap();
        assert_eq!(done["stop"], reason);
        assert_eq!(done["incomplete"], true);
        assert!(!done["message"].as_str().unwrap().is_empty());
        let chat = d.get(&format!("/conversation?id={}", id.as_str().unwrap()));
        let events = chat["events"].as_array().unwrap();
        assert!(events.iter().any(|e| e["text"] == "Once upon a"));
        assert_eq!(events.last().unwrap()["stop"], reason);
    }
}
#[test]
fn an_empty_reply_is_retried_once_then_reported() {
    let (server, root, c) = mock();
    let d = launch(root, c);
    let mut stream = ask(&d, json!({"message":"Anything?"}));
    let (s, _) = request(&server);
    answer(s, "");
    let (s, body) = request(&server);
    assert!(
        body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .ends_with("\n\nYour previous response contained no visible answer or tool call. Continue the user's request from the existing tool results. Call the next tool if needed, or answer with the facts you have.")
    );
    answer(s, "");
    let events = stream.by_ref().collect::<Vec<_>>();
    assert!(
        events.iter().any(|e| e["type"] == "text_delta"
            && e["text"] == "The model did not provide a final answer.")
    );
    assert_eq!(events.last().unwrap()["stop"], "no_answer");
}
#[test]
fn the_third_identical_call_in_a_row_is_skipped() {
    let (server, root, c) = mock();
    let d = launch(root, c);
    let mut stream = ask(&d, json!({"message":"Add it up"}));
    for _ in 0..3 {
        let (mut s, _) = request(&server);
        tool(&mut s, "calculate", json!({"expression":"1+1"}));
    }
    let (s, body) = request(&server);
    let last = body["messages"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["role"], "tool");
    assert_eq!(
        last["content"],
        "Skipped this repeated call with identical arguments. Use the previous result. Continue with the remaining work or answer the user."
    );
    answer(s, "2");
    let events = stream.by_ref().collect::<Vec<_>>();
    let skipped = events
        .iter()
        .filter(|e| e["type"] == "tool_result")
        .nth(2)
        .unwrap();
    assert_eq!(skipped["reason"], "repeated_call");
    assert_eq!(skipped["repeat_count"], 3);
    assert_eq!(
        skipped["text"],
        "Skipped a duplicate step. Its result is already available."
    );
    assert_eq!(events.last().unwrap()["stop"], "answered");
}

#[test]
fn backups_read_only_saved_revisions_and_exclude_temporary_conversations() {
    let (server, root, mut config) = mock();
    config["history_days"] = json!(0);
    let d = launch(root, config);
    let turn = |id: &str, text: &str| {
        let mut response = ask(&d, json!({"conversation_id":id,"message":text}));
        let id = response.next().unwrap()["conversation_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (s, _) = request(&server);
        answer(s, text);
        let events: Vec<_> = response.collect();
        assert_eq!(events.last().unwrap()["stop"], "answered");
        (id, events)
    };
    let backup = || d.get("/export")["data"]["conversations"].take();
    let (temporary, _) = turn("", "Temporary content");
    assert_eq!(backup(), json!([]));
    let dest = d.root.path().join("chosen.md");
    d.post(
        "/conversations/export",
        json!({"path":dest,"id":temporary}),
        200,
    );
    assert!(
        fs::read_to_string(&dest)
            .unwrap()
            .contains("Temporary content")
    );
    let mut settings = d.get("/settings")["settings"].take();
    settings["history_days"] = json!(30);
    d.save(settings, 200);
    d.post(
        "/conversations/pin",
        json!({"id":temporary,"pinned":true}),
        200,
    );
    assert_eq!(d.get("/conversations")["conversations"][0]["pinned"], true);
    assert_eq!(backup(), json!([]));
    assert!(
        !d.root
            .path()
            .join(format!("data/happy-bot/conversations/{temporary}.json"))
            .exists()
    );
    turn(&temporary, "Still temporary");
    assert_eq!(backup(), json!([]));
    let (saved, _) = turn("", "Persisted");
    let original = backup();
    assert_eq!(original.as_array().unwrap().len(), 1);
    assert_eq!(original[0]["id"], saved);
    let dir = d.root.path().join("data/happy-bot/conversations");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    let (_, events) = turn(&saved, "Unsaved after write failure");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "notice" && e.to_string().contains("could not be saved"))
    );
    assert_eq!(backup(), original);
    let mut settings = d.get("/settings")["settings"].take();
    settings["history_days"] = json!(0);
    d.save(settings, 200);
    let mut settings = d.get("/settings")["settings"].take();
    settings["history_days"] = json!(30);
    d.save(settings, 200);
    d.post("/conversations/pin", json!({"id":saved,"pinned":true}), 200);
    assert_eq!(backup(), json!([]));
}

#[test]
fn complete_long_answers_survive_restart_replay_and_markdown_export() {
    let (server, root, config) = mock();
    let mut d = launch(root, config);
    let expected = format!("{} LAST WORD", "é🦀".repeat(10100));
    let mut ids = vec![];
    for chunk in [expected.len(), 100] {
        let mut response = ask(&d, json!({"message":"Long answer please"}));
        let id = response.next().unwrap()["conversation_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let (mut s, _) = request(&server);
        for part in expected.chars().collect::<Vec<_>>().chunks(chunk) {
            let row = json!({"choices":[{"delta":{"content":part.iter().collect::<String>()}}]});
            writeln!(s, "data: {row}\n").unwrap();
        }
        answer(s, "");
        assert_eq!(response.last().unwrap()["stop"], "answered");
        ids.push(id);
    }
    d.stop();
    // Reproduce the older format on one copy as well.
    let dir = d.root.path().join("data/happy-bot/conversations");
    let mut legacy: Value =
        serde_json::from_slice(&fs::read(dir.join(format!("{}.json", ids[0]))).unwrap()).unwrap();
    legacy["id"] = json!("legacy");
    for event in legacy["events"].as_array_mut().unwrap() {
        if event["type"] == "text_delta" {
            event["text"] = json!(expected.chars().take(20_000).collect::<String>());
        }
    }
    fs::write(dir.join("legacy.json"), legacy.to_string()).unwrap();
    ids.push("legacy".to_string());
    let next = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    for id in ids {
        let view = next.get(&format!("/conversation?id={id}"));
        let shown = view["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["type"] == "text_delta")
            .map(|e| e["text"].as_str().unwrap())
            .collect::<String>();
        assert!(
            shown == expected,
            "replayed {} of {} bytes",
            shown.len(),
            expected.len()
        );
        let dest = next.root.path().join(format!("{id}.md"));
        next.post("/conversations/export", json!({"path":dest,"id":id}), 200);
        assert!(fs::read_to_string(dest).unwrap().contains(&expected));
    }
}
