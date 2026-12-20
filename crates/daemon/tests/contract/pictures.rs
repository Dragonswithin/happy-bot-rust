//! Picture making routes against an isolated daemon, served by the loopback
//! fixture in `picture_fixture.rs`. No hosted service, real unit, clipboard
//! or wallpaper is touched, and the picture catalog is marked fresh so
//! nothing is fetched.
use super::picture_fixture::*;
use super::*;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[test]
fn own_service_is_checked_saved_and_makes_pictures_in_sessions_and_chat() {
    let f = Fixture::start();
    let d = launch(
        json!({"models":{"Local":private_model(&f)},"model_order":["Local"]}),
        |_| {},
    );
    let info = slow_get(&d, "/pictures");
    assert_eq!(info["ok"], true, "{info}");
    assert_eq!(info["enabled"], false);
    assert_eq!(info["has_key"], false);
    assert!(info.get("api_key").is_none());
    assert_eq!(info["services"]["openai"]["url"], "https://api.openai.com");
    assert_eq!(
        info["services"]["google"]["model"],
        "gemini-nano-banana-2.1"
    );
    assert_eq!(info["recommended"]["quality"], "standard");
    assert_eq!(info["setup"]["state"], "idle");
    assert!(
        !info["local"]["models"].as_array().unwrap().is_empty(),
        "{}",
        info["local"]
    );
    assert_eq!(d.get("/pictures/local")["state"], "idle");

    let own = json!({"service":"openai","url":f.url(),"model":"","api_key":null,"own_server":true});
    let checked = d.post("/pictures/check", own.clone(), 200);
    assert_eq!(checked["detail"], "1 model(s) offered");
    let bad = d.post(
        "/pictures/check",
        json!({"service":"openai","url":"ftp://x"}),
        400,
    );
    assert_eq!(bad["code"], "invalid");
    assert_eq!(
        bad["error"],
        "pictures.url must be an http:// or https:// address"
    );
    let tested = d.post("/pictures/test", own.clone(), 200);
    let first = &tested["pictures"][0];
    let file = PathBuf::from(first["file"].as_str().unwrap());
    assert_eq!(fs::read(&file).unwrap(), PNG);
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(file.starts_with(d.root.path().join("data/happy-bot/pictures")));
    assert_eq!(first["cost"], 0.0);
    assert!(
        saved(&d)
            .get("pictures")
            .is_none_or(|p| p["enabled"] != true),
        "a test saves nothing"
    );

    let mut save = own.clone();
    save["family_safe"] = true.into();
    let on = d.post("/pictures", save, 200);
    assert_eq!(on["enabled"], true, "{on}");
    assert_eq!(on["url"], f.url());
    assert!(
        saved(&d)["ui"]["start_screen"]
            .as_array()
            .unwrap()
            .contains(&json!("pictures"))
    );
    let higher = d.post("/pictures", json!({"quality":"higher"}), 200);
    assert_eq!(higher["quality"], "higher");
    assert_eq!(higher["url"], f.url());
    assert_eq!(
        d.post("/pictures", json!({"quality":"best"}), 400)["error"],
        r#"pictures.quality must be "standard" or "higher""#
    );
    d.post("/pictures", json!({"quality":"standard"}), 200);

    // The start screen: described by the private model, drawn, kept in a session.
    let started = d.post(
        "/pictures/make",
        json!({"prompt":"a fox","size":"wide"}),
        200,
    );
    assert_eq!(started["state"], "working");
    assert_eq!(started["step"], "describing");
    assert_eq!(
        d.post("/pictures/make", json!({"prompt":"again"}), 400)["error"],
        "A picture is already being made. Wait for it to finish."
    );
    let done = finished(&d, "/pictures/make");
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(
        done["description"],
        "A red fox in deep snow, soft winter light"
    );
    let session = done["session"].as_str().unwrap().to_owned();
    let drawn: Value = serde_json::from_str(
        f.requests("/v1/images/generations").last().unwrap()["body"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(drawn["size"], "1536x1024");
    assert_eq!(
        drawn["prompt"],
        "A red fox in deep snow, soft winter light, with no text, letters, watermark or signature anywhere"
    );
    let picture = done["pictures"][0]["id"].as_str().unwrap().to_owned();

    // A change to that picture is sent as typed, as an edit, in the same session.
    d.post(
        "/pictures/make",
        json!({"prompt":"make it night","edit":[picture],"session":session}),
        200,
    );
    let edited = finished(&d, "/pictures/make");
    assert_eq!(edited["state"], "done", "{edited}");
    assert_eq!(edited["session"], session.as_str());
    let edit = f.requests("/v1/images/edits").pop().unwrap();
    assert!(
        edit["type"]
            .as_str()
            .unwrap()
            .starts_with("multipart/form-data; boundary=")
    );
    assert!(
        edit["body"]
            .as_str()
            .unwrap()
            .contains("name=\"image[]\"; filename=\"picture-0.png\"")
    );
    let kept = d.get(&format!("/pictures/session?id={session}"));
    assert_eq!(kept["kind"], "pictures");
    assert_eq!(kept["title"], "a fox");
    assert_eq!(kept["pictures"].as_array().unwrap().len(), 2);
    assert_eq!(kept["pictures"][1]["asked"], "make it night");
    assert!(
        kept["pictures"][0]["file"]
            .as_str()
            .unwrap()
            .ends_with(".png")
    );
    let listed = d.get("/conversations");
    assert_eq!(
        d.get("/conversations?kind=chat")["conversations"],
        json!([])
    );
    assert!(
        listed["conversations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == session.as_str() && c["kind"] == "pictures" && c["requests"] == 2),
        "{listed}"
    );

    // Family-safe: the word check, then the private model's judgement.
    d.post(
        "/pictures/make",
        json!({"prompt":"a nude statue","as_written":true}),
        200,
    );
    let refused = finished(&d, "/pictures/make");
    assert_eq!(refused["state"], "failed");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("(it mentions nude)"),
        "{refused}"
    );
    d.post(
        "/pictures/make",
        json!({"prompt":"an epic dragon battle","as_written":true}),
        200,
    );
    let judged = finished(&d, "/pictures/make");
    assert!(
        judged["error"]
            .as_str()
            .unwrap()
            .contains("judged unsuitable"),
        "{judged}"
    );

    // Save, copy and set as wallpaper.
    let path = PathBuf::from(
        d.post("/pictures/save", json!({"id":picture}), 200)["path"]
            .as_str()
            .unwrap(),
    );
    assert_eq!(path.parent().unwrap(), home(&d).join("Pictures/Happy Bot"));
    assert!(
        path.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("a-red-fox-in-deep-snow-")
    );
    assert_eq!(fs::read(&path).unwrap(), PNG);
    d.post("/pictures/copy", json!({"id":picture}), 200);
    assert_eq!(fs::read(home(&d).join("clipboard")).unwrap(), PNG);
    assert_eq!(
        fs::read_to_string(home(&d).join("clipboard.args"))
            .unwrap()
            .trim(),
        "--type image/png"
    );
    let old = home(&d).join("old.png");
    fs::write(&old, PNG).unwrap();
    fs::write(
        home(&d).join("wallpaper.json"),
        json!({"plugin":"org.kde.image","image":old}).to_string(),
    )
    .unwrap();
    let set = d.post("/pictures/wallpaper", json!({"id":picture}), 200);
    assert_eq!(set["path"], path.to_str().unwrap());
    assert_eq!(
        fs::read_to_string(home(&d).join("applied")).unwrap().trim(),
        path.to_str().unwrap()
    );
    let journal = fs::read_to_string(d.root.path().join("runtime/happy-bot/undo.jsonl")).unwrap();
    assert!(
        journal.contains("\"kind\":\"wallpaper\"") && journal.contains(old.to_str().unwrap()),
        "{journal}"
    );
    assert_eq!(
        d.post("/pictures/save", json!({"id":"../../etc/passwd"}), 400)["error"],
        "That is not a picture Happy Bot made."
    );

    // The chat's make_picture tool: a card with the kept picture.
    let mut events = ask(&d, json!({"message":"Draw me a lighthouse"}));
    let result = events.find(|e| e["type"] == "tool_result").unwrap();
    assert_eq!(result["name"], "make_picture");
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["card"]["kind"], "pictures");
    assert!(Path::new(result["card"]["pictures"][0]["file"].as_str().unwrap()).is_file());
    let text: Value = serde_json::from_str(result["text"].as_str().unwrap()).unwrap();
    assert!(
        text["note"]
            .as_str()
            .unwrap()
            .contains("call make_picture again")
    );
    let chat = f
        .requests("/v1/chat/completions")
        .into_iter()
        .find(|r| r["body"].as_str().unwrap().contains("Draw me a lighthouse"))
        .unwrap();
    assert!(
        chat["body"]
            .as_str()
            .unwrap()
            .contains("Family-safe pictures are on"),
        "the tool is offered with its rules"
    );
    assert!(events.any(|e| e["type"] == "done"));

    // Delete a picture, pin and delete the session, then turn picture making off.
    d.post(
        "/pictures/delete",
        json!({"id":picture,"session":session}),
        200,
    );
    assert!(
        d.get(&format!("/pictures/session?id={session}"))["pictures"]
            .as_array()
            .unwrap()
            .len()
            == 1
    );
    d.post(
        "/conversations/pin",
        json!({"id":session,"pinned":true}),
        200,
    );
    assert_eq!(
        d.get("/conversations")["conversations"][0]["id"],
        session.as_str()
    );
    d.post("/conversations/delete", json!({"id":session}), 200);
    assert_eq!(
        d.post("/pictures/delete", json!({"id":"0123456789abcdef"}), 400)["code"],
        "invalid"
    );
    let missing = d.post(
        "/conversations/pin",
        json!({"id":session,"pinned":true}),
        404,
    );
    assert_eq!(missing["ok"], false);
    let off = d.post("/pictures", json!({"enabled":false}), 200);
    assert_eq!(off["enabled"], false);
    assert!(
        !saved(&d)["ui"]["start_screen"]
            .as_array()
            .unwrap()
            .contains(&json!("pictures"))
    );
    assert_eq!(
        d.post("/pictures/make", json!({"prompt":"a fox"}), 400)["error"],
        "Picture making is not set up. Set it up in the setup wizard's Image generation step."
    );
}

#[test]
fn other_services_limits_and_local_only() {
    let f = Fixture::start();
    let d = launch(json!({}), |_| {});
    let comfy = json!({"service":"comfyui","url":f.url(),"model":"","api_key":""});
    assert_eq!(
        d.post("/pictures/check", comfy.clone(), 200)["detail"],
        "sd15.safetensors"
    );
    assert_eq!(
        fs::read(
            d.post("/pictures/test", comfy, 200)["pictures"][0]["file"]
                .as_str()
                .unwrap()
        )
        .unwrap(),
        PNG
    );
    let queued: Value =
        serde_json::from_str(f.requests("/prompt")[0]["body"].as_str().unwrap()).unwrap();
    assert_eq!(
        queued["prompt"]["1"]["inputs"]["ckpt_name"],
        "sd15.safetensors"
    );
    assert_eq!(queued["prompt"]["4"]["inputs"]["width"], 1024);
    let forge = json!({"service":"automatic1111","url":f.url(),"model":"","api_key":""});
    assert_eq!(
        d.post("/pictures/check", forge.clone(), 200)["detail"],
        "1 model(s)"
    );
    d.post("/pictures/test", forge, 200);
    let sent: Value =
        serde_json::from_str(f.requests("/sdapi/v1/txt2img")[0]["body"].as_str().unwrap()).unwrap();
    assert_eq!(sent["steps"], 25);

    // An online service must not resolve to this computer, and the key stays out of messages.
    let online = json!({"service":"openai","url":f.url(),"model":"","api_key":"sk-secret","own_server":false});
    let refused = d.post("/pictures/check", online, 400);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("not a public address"),
        "{refused}"
    );
    assert!(!refused.to_string().contains("sk-secret"));
    let wrong = d.post(
        "/pictures/check",
        json!({"service":"openai","url":format!("{}/nowhere",f.url()),"own_server":true}),
        400,
    );
    assert!(
        wrong["error"]
            .as_str()
            .unwrap()
            .starts_with("The image service could not make the picture (404"),
        "{wrong}"
    );
    drop(d);

    // This month's spending limit is checked before anything is sent.
    let month = chrono::Local::now().format("%Y-%m").to_string();
    let config = json!({"pictures":{"enabled":true,"service":"openai","url":"https://api.openai.com","api_key":"sk-secret",
        "own_server":false,"monthly_cap":0.4}});
    let d = launch(config.clone(), |root| {
        let ledger = json!({month.clone():{"pictures:openai:default":{"input_tokens":0,"output_tokens":0,"cost":0.5,"pictures":10}}});
        fs::write(root.join("data/happy-bot/spend.json"), ledger.to_string()).unwrap();
    });
    assert_eq!(slow_get(&d, "/pictures")["spent"], 0.5);
    d.post(
        "/pictures/make",
        json!({"prompt":"a fox","as_written":true}),
        200,
    );
    let capped = finished(&d, "/pictures/make");
    assert!(
        capped["error"]
            .as_str()
            .unwrap()
            .contains("reached this month's spending limit (0.40)"),
        "{capped}"
    );
    drop(d);

    // Unknown spending on this service blocks it, unrelated records do not.
    let d = launch(config.clone(), |root| {
        let ledger = json!({month.clone():{"pictures:openai:default":{"cost":"unknown"}}});
        fs::write(root.join("data/happy-bot/spend.json"), ledger.to_string()).unwrap();
    });
    assert!(slow_get(&d, "/pictures")["spent"].is_null());
    d.post(
        "/pictures/make",
        json!({"prompt":"a fox","as_written":true}),
        200,
    );
    let unknown = finished(&d, "/pictures/make");
    assert!(
        unknown["error"]
            .as_str()
            .unwrap()
            .contains("spending ledger"),
        "{unknown}"
    );
    let path = d.root.path().join("data/happy-bot/spend.json");
    fs::write(
        &path,
        json!({month:{"other":{"cost":"unknown"}}}).to_string(),
    )
    .unwrap();
    assert_eq!(slow_get(&d, "/pictures")["spent"], 0.);
    fs::write(&path, "{}").unwrap();
    assert_eq!(slow_get(&d, "/pictures")["spent"], 0.);
    drop(d);

    // Local Only turns an online service off, and the tool is no longer offered.
    let mut local = config;
    local["agent"] = json!({"local_only":true});
    let d = launch(local, |_| {});
    d.post(
        "/pictures/make",
        json!({"prompt":"a fox","as_written":true}),
        200,
    );
    let blocked = finished(&d, "/pictures/make");
    assert!(
        blocked["error"]
            .as_str()
            .unwrap()
            .starts_with("Local only is on"),
        "{blocked}"
    );
}

#[test]
fn the_reference_generator_unit_starts_on_demand_and_is_removed() {
    let f = Fixture::start();
    let port = f.port;
    let units_root = Arc::new(Mutex::new(PathBuf::new()));
    let seen = units_root.clone();
    let config = json!({"pictures":{"enabled":true,"service":"local","url":f.url(),"api_key":"k3y","model":"sdxs-512","own_server":true}});
    let d = launch(config, move |root| {
        let location = root.join("data/happy-bot/features/pictures");
        fs::create_dir_all(&location).unwrap();
        fs::write(location.join("api-key"), "k3y\n").unwrap();
        let units = root.join("config/systemd/user");
        fs::create_dir_all(&units).unwrap();
        // Exactly as the Python reference writes it.
        let unit = format!(
            "[Unit]\nDescription=Happy Bot pictures (SDXS-512)\nX-HappyBot=yes\nX-HappyBot-Model=sdxs-512\nPartOf=happy-bot.service\n[Service]\nWorkingDirectory={dir}/sd-r1-vulkan\nExecStart=\"{dir}/sd-r1-vulkan/sd-server\" \"--listen-ip\" \"127.0.0.1\" \"--listen-port\" \"{port}\" \"--api-key-file\" \"{dir}/api-key\" \"--steps\" \"1\"\nRestart=on-failure\n[Install]\nWantedBy=happy-bot.service\n",
            dir = location.display()
        );
        fs::write(units.join("happy-bot-pictures.service"), unit).unwrap();
        fs::set_permissions(
            units.join("happy-bot-pictures.service"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        *seen.lock().unwrap() = location;
    });
    let location = units_root.lock().unwrap().clone();
    *f.key.lock().unwrap() = Some(location.join("api-key"));
    *f.up.lock().unwrap() = Some(home(&d).join("started"));

    let info = slow_get(&d, "/pictures");
    assert_eq!(info["local"]["installed"], true, "{}", info["local"]);
    assert_eq!(info["local"]["model"], "sdxs-512");
    d.post(
        "/pictures/make",
        json!({"prompt":"a fox","size":"square","as_written":true}),
        200,
    );
    let done = finished(&d, "/pictures/make");
    assert_eq!(done["state"], "done", "{done}");
    let log = fs::read_to_string(home(&d).join("systemctl.log")).unwrap();
    assert!(
        log.contains("--user start happy-bot-pictures.service"),
        "{log}"
    );
    let drawn = f.requests("/v1/images/generations").pop().unwrap();
    assert_eq!(drawn["auth"], "Bearer k3y");
    let body: Value = serde_json::from_str(drawn["body"].as_str().unwrap()).unwrap();
    assert_eq!(body["size"], "512x512", "the model's own picture size");
    assert!(body.get("model").is_none_or(|m| m == "sdxs-512"));

    let refused = d.post("/pictures/local", json!({"model":"not-a-model"}), 400);
    assert_eq!(
        refused["error"],
        "Choose one of the picture models offered for this computer."
    );

    // Set it up for me, with the server and model already downloaded.
    let local = &info["local"];
    if local["ok"] == true {
        let model = local["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["recommended"] == true)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let doc: Value =
            serde_json::from_str(include_str!("../../src/linux/pictures/picture_models.json"))
                .unwrap();
        let release = doc["server"]["release"].as_str().unwrap();
        for kind in ["vulkan", "cpu"] {
            let dir = location.join(format!("sd-{release}-{kind}"));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("sd-server"), "#!/bin/sh\n").unwrap();
        }
        let entry = doc["models"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == model.as_str())
            .unwrap();
        for file in entry["files"].as_array().unwrap() {
            let repo = file["repo"].as_str().unwrap().replace('/', "__");
            let name = Path::new(file["path"].as_str().unwrap())
                .file_name()
                .unwrap();
            let target = location.join("models").join(repo).join(name);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::File::create(&target)
                .unwrap()
                .set_len(file["bytes"].as_u64().unwrap())
                .unwrap();
        }
        let started = d.post("/pictures/local", json!({"model":model}), 200);
        assert_eq!(started["state"], "working", "{started}");
        let job = finished(&d, "/pictures/local");
        assert_eq!(job["state"], "done", "{job}");
        assert!(
            job["message"]
                .as_str()
                .unwrap()
                .ends_with("Here is its first picture.")
        );
        assert!(Path::new(job["picture"]["file"].as_str().unwrap()).is_file());
        let unit = fs::read_to_string(
            d.root
                .path()
                .join("config/systemd/user/happy-bot-pictures.service"),
        )
        .unwrap();
        assert!(
            unit.contains("X-HappyBotRust=yes")
                && unit.contains(&format!("\"--listen-port\" \"{port}\"")),
            "{unit}"
        );
        assert!(unit.contains(&format!("X-HappyBot-Model={model}")));
        let installed: Value =
            serde_json::from_slice(&fs::read(location.join("installed.json")).unwrap()).unwrap();
        assert_eq!(installed["model"]["id"], model.as_str());
        let pictures = &saved(&d)["pictures"];
        assert_eq!(pictures["model"], model.as_str());
        assert_eq!(pictures["url"], f.url());
        assert_eq!(pictures["api_key"], "k3y");
        assert!(
            fs::read_to_string(home(&d).join("systemctl.log"))
                .unwrap()
                .contains("--user restart happy-bot-pictures.service")
        );
    } else {
        eprintln!("skipping the full setup: {}", local["problem"]);
    }

    let removed = d.post(
        "/pictures/local/remove",
        json!({"delete_downloads":true}),
        200,
    );
    assert_eq!(removed["enabled"], false);
    assert_eq!(removed["local"]["installed"], false);
    assert!(
        !d.root
            .path()
            .join("config/systemd/user/happy-bot-pictures.service")
            .exists()
    );
    assert!(!location.exists());
    assert!(
        fs::read_to_string(home(&d).join("systemctl.log"))
            .unwrap()
            .contains("--user disable --now happy-bot-pictures.service")
    );
}

#[test]
fn retention_retries_a_failed_picture_deletion_without_removing_saved_copies() {
    let d = launch(json!({}), |_| {});
    let dir = d.root.path().join("data/happy-bot/pictures");
    let session = dir.join("sessions/gallery.json");
    fs::create_dir_all(session.parent().unwrap()).unwrap();
    let id = "1234567890abcdef";
    let image = dir.join(format!("{id}.png"));
    let details = dir.join(format!("{id}.json"));
    let saved = home(&d).join("copy.png");
    fs::write(&saved, PNG).unwrap();
    fs::write(&image, PNG).unwrap();
    fs::write(&details, json!({"id":id,"prompt":"Sample"}).to_string()).unwrap();
    fs::write(
        &session,
        json!({"id":"gallery","pictures":[{"id":id}]}).to_string(),
    )
    .unwrap();
    let mut settings = d.get("/settings")["settings"].take();
    settings["history_days"] = json!(0);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    d.post("/conversations/delete", json!({"id":"gallery"}), 422);
    d.post("/conversations/delete", json!({"all":true}), 422);
    let result = d.save(settings, 200);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        result["warning"]
            .as_str()
            .unwrap_or_default()
            .contains("retention")
    );
    assert!(session.exists() && image.exists() && details.exists());
    let settings = d.get("/settings")["settings"].take();
    let result = d.save(settings, 200);
    assert!(result.get("warning").is_none(), "{result}");
    assert!(!session.exists() && !image.exists() && !details.exists());
    assert_eq!(fs::read(saved).unwrap(), PNG);
}

#[test]
fn dont_keep_pictures_use_private_previews_and_only_explicit_saves_survive() {
    let f = Fixture::start();
    let mut d = launch(json!({"history_days":0}), |_| {});
    d.post(
        "/pictures",
        json!({"service":"openai","url":f.url(),"own_server":true,"model":""}),
        200,
    );
    d.post(
        "/pictures/make",
        json!({"prompt":"temporary fox", "as_written":true}),
        200,
    );
    let done = finished(&d, "/pictures/make");
    assert_eq!(done["state"], "done", "{done}");
    let session = done["session"].as_str().unwrap();
    let item = &done["pictures"][0];
    let preview = PathBuf::from(item["file"].as_str().unwrap());
    assert!(preview.starts_with(d.root.path().join("runtime/happy-bot/picture-previews")));
    assert_eq!(fs::read(&preview).unwrap(), PNG);
    assert_eq!(
        preview.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!preview.with_extension("json").exists());
    assert_eq!(
        d.get(&format!("/pictures/session?id={session}"))["pictures"][0]["asked"],
        "temporary fox"
    );
    assert_eq!(d.get("/conversations")["conversations"], json!([]));
    assert!(!d.root.path().join("data/happy-bot/pictures").exists());
    let saved = d.post("/pictures/save", json!({"id":item["id"]}), 200);
    let path = PathBuf::from(saved["path"].as_str().unwrap());
    assert_eq!(fs::read(&path).unwrap(), PNG);
    let mut cfg = d.get("/settings")["settings"].take();
    cfg["history_days"] = json!(30);
    d.save(cfg, 200);
    d.post(
        "/pictures/make",
        json!({"session":session,"prompt":"second fox", "as_written":true}),
        200,
    );
    let second = finished(&d, "/pictures/make");
    assert_eq!(second["session"], session);
    assert_eq!(d.get("/conversations")["conversations"], json!([]));
    d.stop();
    assert!(!preview.exists());
    assert!(!d.root.path().join("data/happy-bot/pictures").exists());
    let next = Daemon::start(std::mem::replace(&mut d.root, make_root()));
    assert_eq!(next.get("/conversations")["conversations"], json!([]));
    assert_eq!(fs::read(&path).unwrap(), PNG);
}
