//! Photo search routes against a loopback fake Immich and a temporary
//! picture folder.
//!
//! `HAPPY_BOT_IMMICH_ADDRESSES` points the local-Immich probe at the fake,
//! so a real Immich on the test machine is never contacted. The fake checks
//! the `x-api-key` header on every keyed request. The own Immich is covered
//! from recognition of an existing state to removal with fake `systemctl`;
//! no Compose program is on `PATH`, so readiness reports that.
use super::{fakes::*, *};

const KEY: &str = "Secret-Immich-Key";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake";

fn fake_immich(permissions: Value) -> Server {
    Server::start(move |r| {
        let keyed = r.headers.get("x-api-key").map(String::as_str) == Some(KEY);
        let path = r.path.as_str();
        match (r.method.as_str(), path) {
            ("GET", "/api/server/version") => json(200, json!({"major":3,"minor":4,"patch":2})),
            ("GET", "/api/server/features") => {
                json(200, json!({"smartSearch":true,"facialRecognition":true}))
            }
            _ if !keyed => json(401, json!({"message":"no key"})),
            ("GET", "/api/api-keys/me") => {
                json(200, json!({"name":"Happy Bot","permissions":permissions}))
            }
            ("GET", p) if p.starts_with("/api/search/person?name=") => json(
                200,
                if p.ends_with("=Rex") {
                    json!([{"id":"p1","name":"Rex"}])
                } else {
                    json!([])
                },
            ),
            ("POST", "/api/search/smart" | "/api/search/metadata") => json(
                200,
                json!({"assets":{"items":[
                    {"id":"a1","originalFileName":"beach.jpg","localDateTime":"2023-07-04T10:00:00","type":"IMAGE","originalPath":"/data/library/beach.jpg","exifInfo":{"city":"Nice","country":"France"},"people":[{"name":"Rex"}]}
                ]}}),
            ),
            ("GET", p) if p.starts_with("/api/assets/a1/thumbnail") => {
                (200, "image/png", PNG.to_vec())
            }
            _ => json(404, json!({})),
        }
    })
}
fn launch(root: TempDir, config: Value, local: &str) -> Daemon {
    systemctl(root.path());
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let mut cmd = command(root.path(), "0");
    cmd.env("HAPPY_BOT_IMMICH_ADDRESSES", local);
    Daemon::start_command(root, cmd)
}
fn saved(d: &Daemon) -> Value {
    serde_json::from_slice(&fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap())
        .unwrap()
}

#[test]
fn connect_check_save_and_search_an_immich() {
    let immich = fake_immich(json!(["asset.read", "asset.view", "person.read"]));
    let d = launch(make_root(), json!({}), &immich.url);
    let view = d.get("/photos");
    assert_eq!(view["enabled"], false);
    assert_eq!(view["found"]["url"], immich.url);
    assert_eq!(view["found"]["version"], "3.4.2");
    assert_eq!(view["readiness"]["compose"], false);
    assert_eq!(view["immich"], json!({"installed":false}));
    assert_eq!(view["setup"]["state"], "idle");
    assert_eq!(view["index"]["state"], "idle");
    let no_key = d.post(
        "/photos/check",
        json!({"url":immich.url,"api_key":null}),
        400,
    );
    assert_eq!(no_key["error"], "Paste the API key you created in Immich.");
    let wrong = d.post(
        "/photos/check",
        json!({"url":immich.url,"api_key":"nope"}),
        400,
    );
    assert!(
        wrong["error"]
            .as_str()
            .unwrap()
            .contains("did not accept this API key")
    );
    let checked = d.post(
        "/photos/check",
        json!({"url":format!("{}/",immich.url),"api_key":KEY,"sample":true}),
        200,
    );
    assert_eq!(checked["version"], "3.4.2");
    assert_eq!(checked["faces"], true);
    assert_eq!(checked["sample"][0]["title"], "beach.jpg");
    assert!(
        checked["sample"][0]["thumbnail"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    let saved_view = d.post(
        "/photos",
        json!({"enabled":true,"url":immich.url,"api_key":KEY,"library_folder":""}),
        200,
    );
    assert_eq!(saved_view["enabled"], true);
    assert_eq!(saved_view["has_key"], true);
    assert_eq!(saved_view["found"], Value::Null);
    assert!(!saved_view.to_string().contains(KEY));
    assert_eq!(saved(&d)["photos"]["api_key"], KEY);
    // A null key reuses the saved one for the same address.
    d.post(
        "/photos/check",
        json!({"url":immich.url,"api_key":null}),
        200,
    );
    let hits = d.get("/photos/search?q=Rex%20at%20the%20beach&limit=3");
    assert_eq!(hits["available"], true);
    assert_eq!(hits["hits"][0]["place"], "Nice, France");
    assert_eq!(hits["hits"][0]["people"], json!(["Rex"]));
    assert_eq!(
        hits["hits"][0]["immich_url"],
        format!("{}/photos/a1", immich.url)
    );
    let smart = immich
        .seen
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|s| s.path == "/api/search/smart")
        .cloned()
        .unwrap();
    let body: Value = serde_json::from_slice(&smart.body).unwrap();
    assert_eq!(body["personIds"], json!(["p1"]));
    assert_eq!(body["query"], "at the beach");
    assert_eq!(d.get("/photos/search?q=ab")["available"], false);
    d.post("/photos", json!({"enabled":false}), 200);
    assert_eq!(
        saved(&d)["photos"]["api_key"],
        KEY,
        "turning off keeps the rest"
    );
    assert_eq!(d.get("/photos/search?q=beach")["available"], false);
}

#[test]
fn missing_permissions_and_local_only_are_explained() {
    let immich = fake_immich(json!(["asset.read"]));
    let d = launch(make_root(), json!({"agent":{"local_only":true}}), "");
    assert_eq!(d.get("/photos")["found"], Value::Null);
    let missing = d.post(
        "/photos/check",
        json!({"url":immich.url,"api_key":KEY}),
        400,
    );
    assert!(
        missing["error"]
            .as_str()
            .unwrap()
            .contains("asset.view, person.read"),
        "{missing}"
    );
    let away = d.post(
        "/photos/check",
        json!({"url":"https://photos.example.org","api_key":KEY}),
        400,
    );
    assert!(away["error"].as_str().unwrap().contains("Local only"));
}

#[test]
fn own_folder_index_finds_photos_by_folder_and_year() {
    let root = make_root();
    let pictures = root.path().join("Pictures/Paris Trip");
    fs::create_dir_all(&pictures).unwrap();
    fs::write(pictures.join("IMG_0001.jpg"), b"jpeg").unwrap();
    fs::write(pictures.join("clip.mp4"), b"video").unwrap();
    fs::write(pictures.join(".hidden.jpg"), b"x").unwrap();
    fs::write(pictures.join("notes.txt"), b"x").unwrap();
    let folder = root.path().join("Pictures");
    let d = launch(root, json!({}), "");
    d.post(
        "/photos",
        json!({"source":"folders","folders":["/nowhere"]}),
        400,
    );
    let view = d.post(
        "/photos",
        json!({"source":"folders","folders":[folder]}),
        200,
    );
    assert_eq!(view["source"], "folders");
    let deadline = Instant::now() + Duration::from_secs(5);
    while d.get("/photos")["index"]["state"] != "done" {
        assert!(Instant::now() < deadline, "index did not finish");
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(d.get("/photos")["index"]["photos"], 2);
    let hits = d.get("/photos/search?q=paris%20photos");
    assert_eq!(hits["hits"].as_array().unwrap().len(), 2, "{hits}");
    let videos = d.get("/photos/search?q=paris%20videos");
    assert_eq!(videos["hits"][0]["title"], "clip.mp4");
    assert_eq!(videos["hits"][0]["thumbnail"], "");
    assert_eq!(d.get("/photos/search?q=paris%201999")["hits"], json!([]));
    let db = d.root.path().join("data/happy-bot/photo-index.sqlite");
    assert!(db.is_file());
    assert_eq!(
        fs::metadata(&db).unwrap().permissions().mode() & 0o777,
        0o600
    );
    d.post("/photos", json!({"enabled":false}), 200);
    assert!(!db.exists(), "turning the own search off deletes its index");
}

#[test]
fn own_immich_is_recognized_and_removed_keeping_pictures() {
    let root = make_root();
    let data = root.path().join("data/happy-bot");
    let folder = data.join("immich");
    fs::create_dir_all(folder.join("library")).unwrap();
    fs::write(data.join("immich-state.json"), json!({"folder":folder,"port":2299,"compose":[],"version":"v3.4.2","pictures":["/p"],"updated":0}).to_string()).unwrap();
    let units = root.path().join("config/systemd/user");
    fs::create_dir_all(&units).unwrap();
    fs::write(
        units.join("happy-bot-immich.service"),
        "[Unit]\nX-HappyBot=yes\n",
    )
    .unwrap();
    fs::set_permissions(
        units.join("happy-bot-immich.service"),
        fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let d = launch(
        root,
        json!({"photos":{"enabled":true,"url":"http://127.0.0.1:2299","api_key":"k"}}),
        "",
    );
    let status = d.post("/services/immich", json!({"action":"status"}), 200)["status"].clone();
    assert_eq!(status["installed"], true);
    assert_eq!(status["url"], "http://127.0.0.1:2299");
    assert_eq!(status["running"], false);
    assert_eq!(d.get("/photos/immich")["immich"]["pictures"], json!(["/p"]));
    let after = d.post("/photos/immich/remove", json!({"delete_data":false}), 200);
    assert_eq!(after["enabled"], false);
    assert_eq!(after["url"], "");
    assert_eq!(after["immich"], json!({"installed":false}));
    assert!(!units.join("happy-bot-immich.service").exists());
    assert!(folder.join("library").exists(), "Immich's data is kept");
    let bad = d.post(
        "/photos/immich",
        json!({"email":"x","name":"","password":"1","pictures":[]}),
        200,
    );
    assert_eq!(bad["state"], "working");
    let deadline = Instant::now() + Duration::from_secs(5);
    let job = loop {
        let job = d.get("/photos/immich");
        if job["state"] != "working" {
            break job;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(job["state"], "failed");
    assert!(
        job["message"]
            .as_str()
            .unwrap()
            .contains("at least 8 characters")
    );
}
