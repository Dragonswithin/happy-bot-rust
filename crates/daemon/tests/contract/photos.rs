//! Photo search routes against a loopback fake Immich and a temporary
//! picture folder.
//!
//! `HAPPY_BOT_IMMICH_ADDRESSES` points the local-Immich probe at the fake,
//! so a real Immich on the test machine is never contacted. The fake checks
//! the `x-api-key` header on every keyed request. The own Immich is covered
//! from recognition of an existing state to removal with fake `systemctl`;
//! no Compose program is on `PATH`, so readiness reports that.
//!
//! The own folder index reads photos built by `photo_samples` (the daemon's
//! `photos/samples.rs`), and `HAPPY_BOT_GEONAMES_MIRROR` points the place
//! names download at a loopback fake GeoNames, so geonames.org is never
//! contacted.
use super::{fakes::*, photo_samples as samples, *};
use std::{os::unix::fs::MetadataExt, path::PathBuf};

pub(super) const KEY: &str = "Secret-Immich-Key";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake";

pub(super) fn fake_immich(permissions: Value) -> Server {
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
/// A fake GeoNames with the reference test's three towns among enough
/// far-away filler rows to pass the completeness check.
fn fake_geonames() -> Server {
    let mut rows = vec![
        ("Paris", 48.85341, 2.3488, "FR", "11"),
        ("Versailles", 48.80359, 2.13424, "FR", "11"),
        ("Monterey", 36.60024, -121.89468, "US", "CA"),
    ];
    for n in 0..1000 {
        rows.push(("Filler", -80.0, f64::from(n) / 10.0 - 50.0, "AQ", "00"));
    }
    let cities = samples::cities(&rows);
    Server::start(move |r| {
        match r.path.as_str() {
        "/countryInfo.txt" => (
            200,
            "text/plain",
            b"#ISO\tISO3\tnum\tfips\tCountry\nFR\tFRA\t250\tFR\tFrance\nUS\tUSA\t840\tUS\tUnited States\n".to_vec(),
        ),
        "/admin1CodesASCII.txt" => (
            200,
            "text/plain",
            "FR.11\tÎle-de-France\tIle-de-France\t1\nUS.CA\tCalifornia\tCalifornia\t2\n"
                .as_bytes()
                .to_vec(),
        ),
        "/cities1000.zip" => (200, "application/zip", cities.clone()),
        _ => (404, "text/plain", vec![]),
    }
    })
}
fn launch(root: TempDir, config: Value, local: &str) -> Daemon {
    launch_places(root, config, local, "http://127.0.0.1:9/")
}
fn launch_places(root: TempDir, config: Value, local: &str, places: &str) -> Daemon {
    systemctl(root.path());
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let mut cmd = command(root.path(), "0");
    cmd.env("HAPPY_BOT_IMMICH_ADDRESSES", local)
        .env("HAPPY_BOT_GEONAMES_MIRROR", places);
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

/// The reference index test's folder: two EXIF photos, a video with a
/// place, an undated scan, and files that are left out.
fn picture_folder(root: &Path) -> PathBuf {
    let folder = root.join("Pictures");
    fs::create_dir_all(folder.join("2023 Paris trip")).unwrap();
    fs::create_dir_all(folder.join(".hidden")).unwrap();
    let canon = samples::Exif::default();
    fs::write(
        folder.join("2023 Paris trip/IMG_0001.jpg"),
        samples::jpeg(&canon),
    )
    .unwrap();
    let samsung = samples::Exif {
        make: "samsung",
        model: "Galaxy S26",
        taken: "2026:11:13 15:29:34",
        gps: Some((36.6002, -121.8947)),
        ..samples::Exif::default()
    };
    fs::write(folder.join("IMG_0002.JPG"), samples::jpeg(&samsung)).unwrap();
    let august = chrono::DateTime::parse_from_rfc3339("2024-08-01T12:00:00Z").unwrap();
    fs::write(
        folder.join("clip.mp4"),
        samples::mp4(august.timestamp(), "+48.85+002.35/"),
    )
    .unwrap();
    fs::write(folder.join("notes.txt"), "not a photo").unwrap();
    fs::write(folder.join(".hidden/secret.jpg"), samples::jpeg(&canon)).unwrap();
    let scan = folder.join("scan.png");
    fs::write(&scan, b"\x89PNG\r\n\x1a\n").unwrap();
    let may_2020 = chrono::NaiveDate::from_ymd_opt(2020, 5, 5)
        .unwrap()
        .and_hms_opt(12, 0, 0)
        .unwrap()
        .and_local_timezone(chrono::Local)
        .unwrap();
    let when = std::time::UNIX_EPOCH + Duration::from_secs(may_2020.timestamp() as u64);
    fs::File::options()
        .write(true)
        .open(&scan)
        .unwrap()
        .set_modified(when)
        .unwrap();
    folder
}
fn indexed(d: &Daemon) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let index = d.get("/photos")["index"].clone();
        if index["state"] == "done" || index["state"] == "failed" {
            return index;
        }
        assert!(Instant::now() < deadline, "index did not finish: {index}");
        thread::sleep(Duration::from_millis(20));
    }
}
fn titles(d: &Daemon, q: &str) -> Vec<String> {
    let hits = d.get(&format!("/photos/search?q={}", q.replace(' ', "%20")));
    hits["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["title"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn own_index_finds_photos_by_date_place_camera_folder_and_kind() {
    let geonames = fake_geonames();
    let root = make_root();
    let folder = picture_folder(root.path());
    // An index this port wrote before reading details: same size and time,
    // no camera. It must be read again.
    let first = folder.join("2023 Paris trip/IMG_0001.jpg");
    let meta = fs::metadata(&first).unwrap();
    let stamp = meta.mtime() * 1_000_000_000 + meta.mtime_nsec();
    let old = root.path().join("data/happy-bot/photo-index.sqlite");
    let db = rusqlite::Connection::open(&old).unwrap();
    db.execute_batch("CREATE TABLE photos (path TEXT PRIMARY KEY, size INTEGER, stamp INTEGER, taken TEXT, lat REAL, lon REAL, place TEXT, camera TEXT, video INTEGER, words TEXT, place_words TEXT)").unwrap();
    db.execute(
        "INSERT INTO photos VALUES (?1, ?2, ?3, '2001-01-01T00:00:00', NULL, NULL, '', '', 0, ' img 0001 jpg', '')",
        rusqlite::params![first.to_str().unwrap(), meta.len() as i64, stamp],
    )
    .unwrap();
    drop(db);
    let d = launch_places(root, json!({}), "", &geonames.url);
    d.post(
        "/photos",
        json!({"source":"folders","folders":[folder]}),
        200,
    );
    let index = indexed(&d);
    assert_eq!(index["state"], "done", "{index}");
    assert_eq!(
        index["photos"], 4,
        "the text file and the hidden folder are left out"
    );
    assert_eq!(index["places"], true);
    assert_eq!(index["message"], "");
    assert_eq!(
        titles(&d, "photos"),
        ["IMG_0002.JPG", "clip.mp4", "IMG_0001.jpg", "scan.png"]
    );
    assert_eq!(titles(&d, "Paris 2023"), ["IMG_0001.jpg"]);
    assert_eq!(
        titles(&d, "paris"),
        ["clip.mp4", "IMG_0001.jpg"],
        "by place and by folder"
    );
    assert_eq!(titles(&d, "ile de france videos"), ["clip.mp4"]);
    assert_eq!(titles(&d, "monterey"), ["IMG_0002.JPG"]);
    assert_eq!(titles(&d, "samsung november 2026"), ["IMG_0002.JPG"]);
    assert_eq!(titles(&d, "canon"), ["IMG_0001.jpg"]);
    assert_eq!(
        titles(&d, "photos from 2020"),
        ["scan.png"],
        "the file's own time"
    );
    assert_eq!(titles(&d, "trip"), ["IMG_0001.jpg"]);
    assert!(titles(&d, "dog").is_empty());
    let hit = d.get("/photos/search?q=monterey")["hits"][0].clone();
    assert_eq!(hit["taken"], "2026-11-13T15:29:34");
    assert_eq!(hit["place"], "Monterey, California, United States");
    assert_eq!(hit["people"], json!([]));
    assert_eq!(hit["video"], false);
    let places = d
        .root
        .path()
        .join("data/happy-bot/features/place-names.sqlite");
    assert_eq!(
        fs::metadata(&places).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let mut fetched = geonames.paths();
    fetched.sort();
    assert_eq!(
        fetched,
        [
            "GET /admin1CodesASCII.txt",
            "GET /cities1000.zip",
            "GET /countryInfo.txt"
        ]
    );
}

#[test]
fn local_only_indexes_without_place_names() {
    let geonames = fake_geonames();
    let root = make_root();
    let folder = picture_folder(root.path());
    let d = launch_places(
        root,
        json!({"agent":{"local_only":true}}),
        "",
        &geonames.url,
    );
    d.post(
        "/photos",
        json!({"source":"folders","folders":[folder]}),
        200,
    );
    let index = indexed(&d);
    assert_eq!(index["photos"], 4);
    assert_eq!(index["places"], false);
    assert!(
        index["message"].as_str().unwrap().starts_with(
            "Place names need a one-time 11 MB download from GeoNames, and Local only is on."
        ),
        "{index}"
    );
    assert!(geonames.paths().is_empty(), "nothing was downloaded");
    assert_eq!(titles(&d, "samsung"), ["IMG_0002.JPG"]);
    assert!(titles(&d, "monterey").is_empty());
}

#[test]
fn imports_and_regular_saves_scope_the_running_index_to_the_current_folders() {
    let root = make_root();
    let paris = root.path().join("Albums");
    let toronto = root.path().join("Albums 2");
    for (dir, file) in [(&paris, "Paris.jpg"), (&toronto, "Toronto.jpg")] {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(file), b"jpeg").unwrap();
    }
    let d = launch(root, json!({"agent":{"local_only":true}}), "");
    d.post(
        "/photos",
        json!({"source":"folders","folders":[paris]}),
        200,
    );
    let hits = |q: &str| {
        d.get(&format!("/photos/search?q={q}"))["hits"]
            .as_array()
            .unwrap()
            .len()
    };
    let wait = |name: &str| {
        let start = Instant::now();
        while hits(name) == 0 {
            assert!(start.elapsed() < Duration::from_secs(5), "missing {name}");
            thread::sleep(Duration::from_millis(30));
        }
    };
    wait("Paris");
    let mut data = d.get("/export")["data"].take();
    data["settings"]["photos"]["folders"] = json!([toronto]);
    d.post("/import", json!({"data":data}), 200);
    assert_eq!(hits("Paris"), 0);
    wait("Toronto");
    let mut page = d.get("/settings")["settings"].take();
    page["photos"]["folders"] = json!([paris]);
    d.save(page, 200);
    assert_eq!(hits("Toronto"), 0);
    wait("Paris");
    data["settings"]["photos"]["enabled"] = false.into();
    d.post("/import", json!({"data":data}), 200);
    assert_eq!(d.get("/photos/search?q=Paris")["available"], false);
    assert!(
        !d.root
            .path()
            .join("data/happy-bot/photo-index.sqlite")
            .exists()
    );
}
