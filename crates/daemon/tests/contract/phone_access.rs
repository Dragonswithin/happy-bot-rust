//! Phone access from the outside: the switch, pairing, the pinned session, what a
//! phone may call, and removal. `phone_fixture` plays the phone.
use super::{phone_fixture::*, *};

fn id(d: &Daemon) -> String {
    d.get("/phones")["phones"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn off_by_default_and_nothing_listens_until_it_is_switched_on() {
    let d = phone_daemon(json!({}));
    let view = d.get("/phones");
    assert_eq!(view["enabled"], false);
    assert_eq!(view["state"], "off");
    assert_eq!(view["port"], 47800);
    assert_eq!(view["phones"], json!([]));
    assert_eq!(view["pairing"], Value::Null);
    assert!(!d.root.path().join("data/happy-bot/phones").exists());
    assert_eq!(
        d.post("/phones/pair", json!({}), 403)["code"],
        "disabled",
        "no pairing while the switch is off"
    );
    for bad in [
        json!({}),
        json!({"enabled":"yes"}),
        json!({"port":80}),
        json!({"pause_minutes":99999}),
    ] {
        d.post("/phones", bad, 400);
    }
    let port = switch_on(&d);
    let view = d.get("/phones");
    assert_eq!(
        view["addresses"],
        json!(["192.0.2.20", "198.51.100.7", "2001:db8::20"]),
        "home network and VPN, no containers or addresses that change"
    );
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
    // Private files, and the key is not in any reply.
    let folder = d.root.path().join("data/happy-bot/phones");
    for name in ["phones.json", "computer.key"] {
        let mode = fs::metadata(folder.join(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
    // Paused: closed, and open again by itself or by hand.
    d.post("/phones", json!({"pause_minutes":-1}), 200);
    phones_until(&d, |v| v["state"] == "paused");
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    d.post("/phones", json!({"pause_minutes":0}), 200);
    phones_until(&d, |v| v["state"] == "on");
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
    d.post("/phones", json!({"enabled":false}), 200);
    phones_until(&d, |v| v["state"] == "off");
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn pairs_tests_keeps_and_searches() {
    let mut d = phone_daemon(json!({}));
    let port = switch_on(&d);
    let view = d.post("/phones/pair", json!({}), 200)["pairing"].clone();
    assert_eq!(view["state"], "open");
    let uri = view["uri"].as_str().unwrap();
    let code = view["code"].as_str().unwrap();
    assert!(uri.starts_with("happybot://pair?v=1&k="), "{uri}");
    assert!(uri.contains(&format!(
        "&c={}&p={port}&a=192.0.2.20&a=",
        code.replace('-', "")
    )));
    let rows = view["qr"].as_array().unwrap();
    assert!(rows.len() >= 21 && rows.iter().all(|r| r.as_str().unwrap().len() == rows.len()));

    let mut phone = FakePhone::new(port);
    let stranger = phone.call("GET", "/v1/status", &Value::Null);
    assert_eq!(stranger.unwrap().1["code"], "not_paired");
    let words = phone.prove(code).unwrap();
    // The picture code carries the same key that the handshake showed.
    assert!(
        uri.contains(&format!("&k={}&", b64(&phone.computer.unwrap())).replace("&k=", "?v=1&k="))
    );
    let asked = d.get("/phones")["pairing"].clone();
    assert_eq!(asked["state"], "waiting");
    assert_eq!(asked["name"], "Test phone");
    assert_eq!(asked["words"], json!(words));
    // Not confirmed yet: no reading, no keeping.
    let early = phone.call("GET", "/v1/status", &Value::Null).unwrap();
    assert_eq!(early.0, 403);
    assert_eq!(
        phone.call("POST", "/v1/pair/keep", &json!({})).unwrap().0,
        400
    );
    // Somebody else cannot join or even connect now.
    assert!(FakePhone::new(port).prove(code).is_err());

    d.post("/phones/pair/answer", json!({"accept":true}), 200);
    assert_eq!(phone.get("/v1/pair/wait")["state"], "accepted");
    let status = phone.get("/v1/status");
    assert_eq!(status["link"]["version"], 1);
    assert_eq!(
        status["permissions"],
        json!(["look", "chat", "approve", "tools"])
    );
    assert_eq!(
        phone.get("/v1/search?q=harbour")["hits"][0]["title"],
        "Harbour plan.pdf"
    );
    // The test allows these two reads only, and nothing is on record yet.
    assert_eq!(phone.call("POST", "/v1/unpair", &json!({})).unwrap().0, 404);
    assert_eq!(d.get("/phones")["phones"], json!([]));

    let kept = phone.post("/v1/pair/keep", json!({}));
    assert_eq!(kept["port"], port);
    assert_eq!(kept["addresses"][0], "192.0.2.20");
    let view = d.get("/phones");
    assert_eq!(view["pairing"]["state"], "done");
    assert_eq!(view["phones"][0]["name"], "Test phone");
    assert_eq!(view["phones"][0]["app"], "0.1-test");
    assert!(!view.to_string().contains("confirm_key"));

    // It survives a restart on both sides, with the same computer key.
    d.stop();
    let root = std::mem::replace(&mut d.root, tempfile::tempdir().unwrap());
    drop(d);
    let d = start_again(root);
    phones_until(&d, |v| v["state"] == "on");
    assert_eq!(phone.get("/v1/status")["phone"], "Test phone");
    // An export carries no phone.
    assert!(!d.get("/export").to_string().contains("Test phone"));
}

#[test]
fn a_phone_reaches_only_its_own_list_of_calls() {
    let d = phone_daemon(json!({}));
    let port = switch_on(&d);
    let phone = paired(&d, json!({}));
    for (method, path) in [
        ("GET", "/settings"),
        ("PUT", "/settings"),
        ("GET", "/export"),
        ("GET", "/health"),
        ("POST", "/import"),
        ("GET", "/phones"),
        ("POST", "/phones/update"),
        ("POST", "/tools/call"),
        ("POST", "/v1/settings"),
        ("GET", "/v1/../settings"),
        ("GET", "/v1/status/"),
        ("POST", "/v1/status"),
    ] {
        let (status, body) = phone.call(method, path, &json!({})).unwrap();
        assert_eq!(status, 404, "{method} {path}: {body}");
    }
    // The session token opens nothing here, and no reply contains it.
    let status = phone.get("/v1/status").to_string();
    assert!(
        !status.contains(&d.token) && !status.contains("home"),
        "{status}"
    );
    // The desktop service does not answer on the phones' port in the clear.
    let mut plain = TcpStream::connect(("127.0.0.1", port)).unwrap();
    plain
        .set_read_timeout(Some(Duration::from_secs(12)))
        .unwrap();
    write!(
        plain,
        "GET /health HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\n\r\n",
        d.token
    )
    .unwrap();
    let mut reply = vec![];
    let _ = plain.read_to_end(&mut reply);
    assert!(!String::from_utf8_lossy(&reply).contains("HTTP/1.1"));
}

#[test]
fn removal_ends_open_connections_and_refuses_the_key() {
    let d = phone_daemon(json!({}));
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let (mut open, _) = phone.connect().unwrap();
    send(&mut open, "GET", "/v1/status", &Value::Null, "keep-alive").unwrap();
    let mut first = [0u8; 12];
    open.read_exact(&mut first).unwrap();
    assert_eq!(&first, b"HTTP/1.1 200");
    phones_until(&d, |v| v["phones"][0]["connected"] == true);

    d.post("/phones/remove", json!({"id":id(&d)}), 200);
    let cut = Instant::now();
    let mut rest = vec![];
    let _ = open.read_to_end(&mut rest);
    assert!(
        cut.elapsed() < Duration::from_secs(2),
        "the connection was cut"
    );
    let refused = phone.call("GET", "/v1/status", &Value::Null).unwrap_err();
    assert!(refused.to_lowercase().contains("accessdenied"), "{refused}");
    d.post("/phones/remove", json!({"id":"0000000000000000"}), 404);

    // The other way round: the phone leaves.
    let phone = paired(&d, json!({"tools":false}));
    phone.post("/v1/unpair", json!({}));
    assert_eq!(d.get("/phones")["phones"], json!([]));
    assert!(phone.call("GET", "/v1/status", &Value::Null).is_err());
}

#[test]
fn wrong_codes_and_wrong_computers_are_refused() {
    let d = phone_daemon(json!({}));
    let port = switch_on(&d);
    // Without an open pairing an unknown key does not get past the handshake.
    assert!(
        FakePhone::new(port)
            .call("GET", "/v1/status", &Value::Null)
            .is_err()
    );
    let code = d.post("/phones/pair", json!({}), 200)["pairing"]["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let wrong = if code == "0000-0000" {
        "1111-1111"
    } else {
        "0000-0000"
    };
    let mut phone = FakePhone::new(port);
    for _ in 0..3 {
        assert_eq!(phone.prove(wrong).unwrap_err()["code"], "wrong_code");
    }
    assert_eq!(phone.prove(&code).unwrap_err()["code"], "slow_down");
    thread::sleep(Duration::from_millis(1100));
    phone.prove(&code).unwrap();
    d.post("/phones/pair/answer", json!({"accept":false}), 200);
    assert_eq!(phone.get("/v1/pair/wait")["state"], "declined");
    assert_eq!(d.get("/phones")["phones"], json!([]));
    d.post("/phones/pair/cancel", json!({}), 200);
    assert!(phone.call("GET", "/v1/pair/wait", &Value::Null).is_err());
    // A paired phone that meets another key stops before it sends a request.
    let mut phone = paired(&d, json!({}));
    phone.computer = Some([9; 32]);
    let stopped = phone.call("GET", "/v1/status", &Value::Null).unwrap_err();
    assert!(stopped.contains("wrong computer"), "{stopped}");
}

#[test]
fn permissions_and_folders_are_set_at_the_computer() {
    let d = phone_daemon(json!({}));
    switch_on(&d);
    let phone = paired(&d, json!({"approve":false}));
    assert_eq!(
        phone.get("/v1/status")["permissions"],
        json!(["look", "chat", "tools"])
    );
    let id = id(&d);
    let docs = d.root.path().join("home/Documents");
    let view = d.post(
        "/phones/update",
        json!({"id":id,"name":"  My\nphone ","permissions":{"approve":true,"danger":true},"read_folders":[docs]}),
        200,
    );
    assert_eq!(view["phones"][0]["name"], "My phone");
    assert_eq!(view["phones"][0]["read_folders"], json!([docs]));
    let status = phone.get("/v1/status");
    assert_eq!(status["phone"], "My phone");
    assert_eq!(
        status["permissions"],
        json!(["look", "chat", "approve", "danger", "tools"])
    );
    for bad in [
        json!({"id":id,"permissions":{"chat":false}}),
        json!({"id":id,"permissions":{"everything":true}}),
        json!({"id":id,"read_folders":["/"]}),
        json!({"id":id,"read_folders":["relative"]}),
        json!({"id":id,"name":"   "}),
    ] {
        d.post("/phones/update", bad, 400);
    }
}

#[test]
fn a_question_that_is_too_long_still_gets_its_answer() {
    let d = phone_daemon(json!({}));
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let body = json!({"request_id":"long-0001","message":"x".repeat(6_000_000)});
    // Closing the connection on what is still being sent would destroy the answer.
    for _ in 0..3 {
        let (status, reply) = phone.call("POST", "/v1/ask", &body).unwrap();
        assert_eq!((status, &reply["code"]), (400, &json!("invalid")));
    }
}
