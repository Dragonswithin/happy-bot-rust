//! Searching this computer from a phone and opening what was found, from the outside:
//! each source on its own, what a phone without a right never sees, and which results may
//! be opened on the computer. Photos come from a fake Immich on loopback.
use super::{
    fakes::program,
    phone_fixture::*,
    photos::{KEY, fake_immich},
    turns::{answer, mock, request},
    *,
};

fn code(phone: &FakePhone, path: &str, body: &Value) -> String {
    let (_, reply) = phone.call("POST", path, body).unwrap();
    reply["code"].as_str().unwrap_or("allowed").to_owned()
}
fn change(d: &Daemon, permissions: Value) {
    let id = d.get("/phones")["phones"][0]["id"].clone();
    d.post(
        "/phones/update",
        json!({"id":id,"permissions":permissions}),
        200,
    );
}

#[test]
fn applications_sums_and_folders_are_found_and_opened_on_the_computer() {
    let root = make_root();
    let apps = root.path().join("data/applications");
    fs::create_dir_all(&apps).unwrap();
    fs::write(
        apps.join("org.example.tide.desktop"),
        "[Desktop Entry]\nType=Application\nName=Tide tables\nExec=tide\nIcon=x\n",
    )
    .unwrap();
    let opened = root.path().join("opened");
    for name in [
        "tide",
        "gtk-launch",
        "kstart",
        "xdg-open",
        "gio",
        "kioclient",
    ] {
        let body = format!(r#"echo "{name} $*" >> {}"#, opened.display());
        program(root.path(), name, &body);
    }
    let d = phone_daemon_in(root, json!({}));
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let hits = |q: &str| phone.get(&format!("/v1/find/quick?q={q}"))["hits"].clone();
    let app = hits("tide")[0].clone();
    assert_eq!(app["title"], "Tide tables");
    assert_eq!(app["action"]["type"], "launch");
    assert_eq!(
        hits("12*12")[0]["action"],
        json!({"type":"copy","target":"144"})
    );
    let folder = hits("open%20doc")[0].clone();
    assert_eq!(
        folder["action"],
        json!({"type":"command","target":"Documents"})
    );
    // A typed command is not a result here. It has its own call.
    assert_eq!(hits("mute"), json!([]));

    phone.post("/v1/open", json!({"action":app["action"]}));
    assert!(fs::read_to_string(&opened).unwrap().contains("tide"));
    let harbour = phone.get("/v1/search?q=harbour")["hits"][0].clone();
    let file = json!({"id":harbour["id"],"location":harbour["location"]});
    phone.post("/v1/open", file.clone());
    let mut other = file;
    other["location"] = "/etc/passwd".into();
    assert_ne!(code(&phone, "/v1/open", &other), "allowed");
    for action in [
        json!({"type":"launch","target":"/usr/bin/rm"}),
        json!({"type":"command","target":"mute"}),
        json!({"type":"command","target":"Lock"}),
        json!({"type":"copy","target":"words"}),
        json!({"type":"bookmark","target":"file:///etc/passwd"}),
        json!({"type":"ask","target":"x"}),
    ] {
        let body = json!({"action":action});
        assert_eq!(code(&phone, "/v1/open", &body), "invalid", "{action}");
    }
    change(&d, json!({"approve":false}));
    let body = json!({"action":app["action"]});
    assert_eq!(code(&phone, "/v1/open", &body), "not_allowed");
}

#[test]
fn a_visited_site_leaves_the_recent_list_when_the_phone_says_so() {
    let root = make_root();
    let folder = root.path().join("data/kactivitymanagerd/resources");
    fs::create_dir_all(&folder).unwrap();
    let site = "https://harbour.example/tides";
    let used = chrono::Utc::now().timestamp() - 3600;
    let db = rusqlite::Connection::open(folder.join("database")).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE ResourceScoreCache(targettedResource TEXT, lastUpdate INTEGER);
         CREATE TABLE ResourceInfo(targettedResource TEXT, title TEXT);
         INSERT INTO ResourceScoreCache VALUES('{site}',{used});
         INSERT INTO ResourceInfo VALUES('{site}','Tide tables');"
    ))
    .unwrap();
    let d = phone_daemon_in(root, json!({"ui":{"search_history":true}}));
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let hits = || phone.get("/v1/find/recent")["hits"].clone();
    assert_eq!(hits()[0]["title"], "Tide tables", "{}", hits());
    let remove = json!({"kind":"website","target":site});
    phone.post("/v1/find/recent/remove", remove.clone());
    assert_eq!(hits(), json!([]));
    let odd = json!({"kind":"command","target":"Lock"});
    assert_eq!(code(&phone, "/v1/find/recent/remove", &odd), "invalid");
    change(&d, json!({"approve":false}));
    assert_eq!(
        code(&phone, "/v1/find/recent/remove", &remove),
        "not_allowed"
    );
}

#[test]
fn chats_are_found_by_what_was_said() {
    let (server, root, config) = mock();
    let d = phone_daemon_in(root, config);
    switch_on(&d);
    let phone = paired(&d, json!({}));
    for (number, question, said) in [
        (
            1,
            "Where is the boat?",
            "It lies in the harbour, next to the red crane.",
        ),
        (2, "And lunch?", "Soup is on the stove."),
    ] {
        let ask = json!({"request_id":format!("ask-{number}000"),"message":question});
        let turn = phone.post("/v1/ask", ask);
        answer(request(&server).0, said);
        let events = format!("/v1/turns/{}/events", turn["turn"].as_str().unwrap());
        phone.stream(&events).last().unwrap();
    }
    let found = phone.get("/v1/find/chats?q=CRANE%20harbour");
    assert_eq!(found["hits"].as_array().unwrap().len(), 1, "{found}");
    let hit = &found["hits"][0];
    assert_eq!(
        (&hit["title"], &hit["who"]),
        (&json!("Where is the boat?"), &json!("assistant"))
    );
    assert!(hit["snippet"].as_str().unwrap().contains("red crane"));
    assert_eq!(
        phone.get("/v1/find/chats?q=crane%20soup")["hits"],
        json!([]),
        "all words belong to one message"
    );
    assert_eq!(
        d.get("/conversations/search?q=stove")["hits"][0]["title"],
        "And lunch?"
    );
    assert_eq!(phone.get("/v1/find/recent")["ok"], true);
    // A saved chat is a result only for a phone that may read chats.
    let quick = "/v1/find/quick?q=boat";
    assert_eq!(
        phone.get(quick)["hits"][0]["action"]["type"],
        "conversation"
    );
    change(&d, json!({"chat":false,"approve":false}));
    assert_eq!(phone.get(quick)["hits"], json!([]));
    for kind in ["chats", "recent", "documents", "photos", "web", "photos/a1"] {
        let path = format!("/v1/find/{kind}?q=boat");
        let (status, reply) = phone.call("GET", &path, &Value::Null).unwrap();
        assert_eq!(
            (status, &reply["code"]),
            (403, &json!("not_allowed")),
            "{kind}"
        );
    }
}

#[test]
fn photos_come_as_pictures_and_what_is_not_set_up_says_so() {
    let immich = fake_immich(json!(["asset.read", "asset.view", "person.read"]));
    let photos =
        json!({"photos":{"enabled":true,"source":"immich","url":immich.url,"api_key":KEY}});
    let d = phone_daemon(photos);
    switch_on(&d);
    let phone = paired(&d, json!({}));
    let found = phone.get("/v1/find/photos?q=beach%20with%20Rex");
    let photo = &found["hits"][0];
    assert_eq!(photo["title"], "beach.jpg", "{found}");
    assert!(
        photo["thumbnail"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png")
            || photo["picture"].is_string()
    );
    assert!(!found.to_string().contains(&immich.url));
    let (status, _, large) = phone.fetch("/v1/find/photos/a1");
    assert_eq!(status, 200);
    assert!(large.starts_with(b"\x89PNG"));
    for kind in ["library", "documents", "web"] {
        let found = phone.get(&format!("/v1/find/{kind}?q=harbour"));
        assert_eq!(
            (&found["available"], &found["hits"]),
            (&json!(false), &json!([])),
            "{kind}"
        );
    }
    let (status, _) = phone
        .call("GET", "/v1/find/secrets?q=x", &Value::Null)
        .unwrap();
    assert_eq!(status, 404);
}
