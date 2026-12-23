//! Home Assistant routes and tools against a loopback fake Home Assistant.
//!
//! The fake answers `/api/`, `/api/config`, `/api/states`, `/api/template`
//! and service calls, and refuses a wrong token with 401. Tools run through
//! `/tools/run` (tool lending is on in the test profile), so approval
//! escalation for security devices is observable without a chat. The own
//! Home Assistant is exercised only up to refusal and removal with fake
//! `systemctl`; no container engine is on `PATH`.
use super::{fakes::*, *};

pub(super) const TOKEN: &str = "Secret-Home-Token";

pub(super) fn fake_home() -> Server {
    Server::start(|r| {
        if r.headers.get("authorization").map(String::as_str) != Some(&format!("Bearer {TOKEN}")) {
            return json(401, json!({"message":"no"}));
        }
        match (r.method.as_str(), r.path.as_str()) {
            ("GET", "/api/") => json(200, json!({"message":"API running."})),
            ("GET", "/api/config") => json(
                200,
                json!({"location_name":"Test Home","version":"2026.12.1"}),
            ),
            ("GET", "/api/states") => json(
                200,
                json!([
                    {"entity_id":"light.ceiling","state":"off","attributes":{"friendly_name":"Ceiling"}},
                    {"entity_id":"lock.front","state":"locked","attributes":{"friendly_name":"Front door"}},
                    {"entity_id":"sensor.up_temp","state":"21.5","attributes":{"friendly_name":"Upstairs","device_class":"temperature","unit_of_measurement":"°C"}}
                ]),
            ),
            ("POST", "/api/template") => (
                200,
                "text/plain",
                b"light.ceiling\tLiving Room\nlock.front\tHall\nsensor.up_temp\tUpstairs\n"
                    .to_vec(),
            ),
            ("POST", p) if p.starts_with("/api/services/") => json(200, json!([])),
            _ => json(404, json!({})),
        }
    })
}
fn launch(config: Value) -> Daemon {
    let root = make_root();
    systemctl(root.path());
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    Daemon::start(root)
}
fn saved(d: &Daemon) -> Value {
    serde_json::from_slice(&fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap())
        .unwrap()
}

#[test]
fn connect_view_and_remove_keep_the_token_private() {
    let ha = fake_home();
    let d = launch(json!({}));
    let empty = d.get("/home");
    assert_eq!(empty["ready"], false);
    assert_eq!(empty["own"]["set_up"], false);
    assert_eq!(empty["own"]["job"]["state"], "idle");
    let bad = d.post("/home", json!({"url":ha.url,"token":"wrong"}), 400);
    assert!(
        bad["error"].as_str().unwrap().contains("did not accept"),
        "{bad}"
    );
    d.post("/home", json!({"url":ha.url,"token":null}), 400);
    let plain = d.post(
        "/home",
        json!({"url":"http://93.184.216.34:8123","token":"x"}),
        400,
    );
    assert!(plain["error"].as_str().unwrap().contains("plain http"));
    let ok = d.post(
        "/home",
        json!({"url":format!("{}/",ha.url),"token":TOKEN,"mcp":true}),
        200,
    );
    assert_eq!(ok["name"], "Test Home");
    assert_eq!(ok["ready"], true);
    assert_eq!(ok["mcp"], true);
    assert_eq!(ok["has_token"], true);
    assert!(!ok.to_string().contains(TOKEN));
    let file = saved(&d);
    assert_eq!(file["home"]["token"], TOKEN);
    assert_eq!(file["home"]["url"], ha.url);
    assert_eq!(
        file["tool_servers"]["home-assistant"]["url"],
        format!("{}/api/mcp", ha.url)
    );
    assert_eq!(
        file["tool_servers"]["home-assistant"]["approve_each_call"],
        true
    );
    // A null token keeps the saved one for the same address; mcp off removes ours.
    let again = d.post("/home", json!({"url":ha.url,"token":null,"mcp":false}), 200);
    assert_eq!(again["mcp"], false);
    assert!(saved(&d)["tool_servers"].get("home-assistant").is_none());
    assert!(!d.get("/settings").to_string().contains(TOKEN));
    // Setting up our own is refused while another is connected.
    let refused = d.post("/home/setup", json!({"password":"long enough"}), 400);
    assert!(refused["error"].as_str().unwrap().contains("Disconnect"));
    let gone = d.post("/home/remove", json!({}), 200);
    assert_eq!(gone["ready"], false);
    assert_eq!(saved(&d)["home"]["token"], "");
}

#[test]
fn tools_read_control_and_escalate_security_devices() {
    use super::app_tools::{Step, turn};
    let ha = fake_home();
    let model = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let d = launch(
        json!({"agent":{"serve_tools":true},"home":{"url":ha.url,"token":TOKEN},
        "models":{"bot":{"model":"small","provider":"openai_compatible",
            "base_url":format!("http://{}/v1",model.local_addr().unwrap()),"context_window":16384}},
        "model_order":["bot"]}),
    );
    // As the reference, Home Assistant is a chat's, never lent to other programs.
    let lent = d.get("/tools/catalog")["tools"].clone();
    assert!(
        !lent
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"].as_str().unwrap().starts_with("home_")),
        "{lent}"
    );
    let (results, offered) = turn(
        &d,
        &model,
        &[
            Step("home_devices", json!({}), None),
            Step("home_state", json!({"name":"upstairs temperature"}), None),
            Step(
                "home_control",
                json!({"name":"living room lights","action":"brightness","value":40}),
                None,
            ),
            // A lock always asks first.
            Step(
                "home_control",
                json!({"name":"front door lock","action":"unlock"}),
                Some("deny"),
            ),
        ],
    );
    for n in ["home_devices", "home_state", "home_control"] {
        assert!(offered.contains(&json!(n)), "{offered:?}");
    }
    let text = results[0]["text"].as_str().unwrap();
    assert!(
        text.contains("Living Room:\n  Ceiling (light.ceiling, Living Room): off"),
        "{text}"
    );
    assert!(text.contains("Upstairs (sensor.up_temp, Upstairs): 21.5 °C"));
    assert!(
        results[1]["text"]
            .as_str()
            .unwrap()
            .starts_with("Upstairs (sensor.up_temp")
    );
    assert_eq!(results[2]["ok"], true, "{}", results[2]);
    assert!(
        results[2]["text"]
            .as_str()
            .unwrap()
            .starts_with("Done for 1 device:")
    );
    let call = ha
        .seen
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.path == "/api/services/light/turn_on")
        .cloned()
        .unwrap();
    let body: Value = serde_json::from_slice(&call.body).unwrap();
    assert_eq!(
        body,
        json!({"brightness_pct":40.0,"entity_id":"light.ceiling"})
    );
    assert_eq!(results[3]["ok"], false);
    assert!(!ha.paths().iter().any(|p| p.contains("/api/services/lock")));
}

#[test]
fn own_home_assistant_is_recognized_and_removed_but_foreign_units_are_kept() {
    let root = make_root();
    systemctl(root.path());
    let units = root.path().join("config/systemd/user");
    fs::create_dir_all(&units).unwrap();
    let data = root.path().join("data/happy-bot");
    fs::write(
        data.join("homeassistant-state.json"),
        json!({"port":8130,"user":"me","version":"sha256:abc","engine":"/nonexistent/podman"})
            .to_string(),
    )
    .unwrap();
    fs::create_dir_all(data.join("homeassistant")).unwrap();
    fs::write(
        units.join("happy-bot-homeassistant.service"),
        "[Unit]\nX-HappyBot=yes\n",
    )
    .unwrap();
    fs::set_permissions(
        units.join("happy-bot-homeassistant.service"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    fs::write(
        root.path().join("active"),
        "happy-bot-homeassistant.service\n",
    )
    .unwrap();
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        json!({"home":{"url":"http://127.0.0.1:8130","token":"t"}}).to_string(),
    )
    .unwrap();
    let d = Daemon::start(root);
    let view = d.get("/home");
    assert_eq!(
        view["own"],
        json!({"set_up":true,"in_use":true,"user":"me","url":"http://127.0.0.1:8130","job":{"ok":true,"state":"idle","step":"","error":""}})
    );
    let status = d.post("/services/homeassistant", json!({"action":"status"}), 200);
    assert_eq!(
        status["status"],
        json!({"set_up":true,"running":true,"address":"http://127.0.0.1:8130","version":"sha256:abc"})
    );
    let short = d.post("/home/setup", json!({"password":"short"}), 400);
    assert!(short["error"].as_str().unwrap().contains("at least 8"));
    let removed = d.post("/home/own/remove", json!({"delete_data":false}), 200);
    assert_eq!(removed["ready"], false);
    assert_eq!(removed["own"]["set_up"], false);
    assert!(!units.join("happy-bot-homeassistant.service").exists());
    assert!(data.join("homeassistant").exists(), "the home is kept");
    let kept: Value =
        serde_json::from_slice(&fs::read(data.join("homeassistant-state.json")).unwrap()).unwrap();
    assert_eq!(kept["kept_port"], 8130);
    assert!(
        log(d.root.path(), "systemctl.log")
            .contains("--user disable --now happy-bot-homeassistant.service")
    );
    // A unit without Happy Bot's marker is someone else's and stays.
    fs::write(
        units.join("happy-bot-homeassistant.service"),
        "[Unit]\nDescription=mine\n",
    )
    .unwrap();
    d.post("/home/own/remove", json!({}), 200);
    assert!(units.join("happy-bot-homeassistant.service").exists());
}
