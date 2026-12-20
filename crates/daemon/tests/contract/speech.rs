//! Voice typing, Read aloud and hands-free against an isolated daemon.
//!
//! Every program the daemon would start is a fake on the test's private
//! `PATH`: `pw-record` plays a fixture recording (or blocks), `pw-play`,
//! `piper` and `whisper-cli` log their arguments and write deterministic
//! output, and the Vosk environment's `python` prints wake events on request.
//! The transcription service, the model and the Piper catalog are loopback
//! fixtures; `HAPPY_BOT_PIPER_MIRROR` points the catalog there. No real
//! microphone, speaker, download or session service is used.
use super::*;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    net::TcpListener,
    sync::{Arc, Mutex},
};

/// One received request: path, raw headers and body.
type Request = (String, String, Vec<u8>);
#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<Request>>>);
impl Seen {
    fn requests(&self) -> Vec<Request> {
        self.0.lock().unwrap().clone()
    }
}
type Answer = Box<dyn Fn(&str, &[u8]) -> (u16, String, Vec<u8>) + Send>;
/// A loopback HTTP fixture answering every request with `answer(path, body)`.
fn serve(answer: Answer) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen = Seen::default();
    let log = seen.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            let (mut headers, mut size) = (String::new(), 0);
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some(v) = header.to_lowercase().strip_prefix("content-length:") {
                    size = v.trim().parse().unwrap();
                }
                headers.push_str(&header);
            }
            let mut body = vec![0; size];
            reader.read_exact(&mut body).unwrap();
            let (status, kind, reply) = answer(&path, &body);
            log.0.lock().unwrap().push((path, headers, body));
            let _ = write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                reply.len()
            );
            let _ = stream.write_all(&reply);
        }
    });
    (address, seen)
}
fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = format!(
        "#!/bin/sh\n{}\n",
        body.replace("ROOT", root.to_str().unwrap())
    );
    fs::write(&path, text).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
}
/// Half a second of near silence, then speech, then a long pause.
fn speech() -> Vec<u8> {
    let mut samples: Vec<i16> = vec![10; 8000];
    samples.extend((0..12800).map(|i| if i % 20 < 10 { 4000 } else { -4000 }));
    samples.extend(vec![10; 32000]);
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}
fn fakes(root: &Path) {
    for dir in ["log", "fixtures"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(root.join("fixtures/mic.raw"), speech()).unwrap();
    script(
        root,
        "pw-record",
        r#"echo "$@" >> ROOT/log/pw-record
if [ "$1" = "--raw" ]; then
    if [ -e ROOT/fixtures/mic.hold ]; then
        # Fake a hung device that ignores the first termination request.
        trap '' TERM
        exec /usr/bin/sleep 6
    fi
    exec /usr/bin/cat ROOT/fixtures/mic.raw
fi
exec /usr/bin/sleep 600"#,
    );
    script(
        root,
        "pw-play",
        r#"echo "$@" >> ROOT/log/pw-play
if [ -e ROOT/fixtures/play.hold ]; then exec /usr/bin/sleep 600; fi"#,
    );
    script(
        root,
        "piper",
        r#"echo "$@" >> ROOT/log/piper
/usr/bin/cat > ROOT/log/piper-input
while [ $# -gt 0 ]; do
    if [ "$1" = "--output_file" ]; then out="$2"; fi
    shift
done
printf 'RIFF\000\000\000\000WAVE' > "$out"
/usr/bin/head -c 5000 /dev/zero >> "$out""#,
    );
}
fn launch(root: TempDir, config: Value, mirror: Option<&str>) -> Daemon {
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let mut cmd = command(root.path(), "0");
    if let Some(m) = mirror {
        cmd.env("HAPPY_BOT_PIPER_MIRROR", m);
    }
    Daemon::start_command(root, cmd)
}
fn log(d: &Daemon, name: &str) -> String {
    fs::read_to_string(d.root.path().join("log").join(name)).unwrap_or_default()
}
/// The fake programs write their logs asynchronously: wait for a line.
fn logged(d: &Daemon, name: &str, line: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if log(d, name).contains(line) {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}
fn transcriber(texts: &[&str]) -> (String, Seen) {
    let queue = Mutex::new(texts.iter().map(|s| s.to_string()).collect::<VecDeque<_>>());
    serve(Box::new(move |path, _| {
        if path != "/v1/audio/transcriptions" {
            return (404, "application/json".into(), b"{}".to_vec());
        }
        let mut queue = queue.lock().unwrap();
        let text = if queue.len() > 1 {
            queue.pop_front().unwrap()
        } else {
            queue.front().cloned().unwrap_or_default()
        };
        (
            200,
            "application/json".into(),
            json!({"text":text}).to_string().into_bytes(),
        )
    }))
}
fn finished(d: &Daemon, job: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = d.get(&format!("/speech/status?job={job}"));
        if status["playing"] != true {
            return status;
        }
        assert!(Instant::now() < deadline, "reading did not finish");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn voice_typing_records_transcribes_and_refuses() {
    let root = make_root();
    fakes(root.path());
    let (service, seen) = transcriber(&[" hello there "]);
    let voice = json!({"enabled":true,"base_url":format!("{service}/v1"),"api_key":"Speech-Key","language":"en"});
    let d = launch(root, json!({"voice":voice}), None);
    assert_eq!(d.get("/settings")["settings"]["voice"]["enabled"], true);
    let heard = d.post("/voice/listen", json!({}), 200);
    assert_eq!(heard, json!({"ok":true,"text":"hello there"}));
    let (path, headers, body) = seen.requests().remove(0);
    assert_eq!(path, "/v1/audio/transcriptions");
    assert!(headers.contains("Bearer Speech-Key"), "{headers}");
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("name=\"language\"\r\n\r\nen\r\n"));
    assert!(text.contains("filename=\"speech.wav\"") && text.contains("RIFF"));
    assert!(
        !text.contains("name=\"model\""),
        "an empty model is not sent"
    );
    assert!(log(&d, "pw-record").starts_with("--raw --rate 16000 --channels 1 --format s16"));

    // Near silence is never sent; an empty device is unavailable, not a bad gateway.
    let mic = d.root.path().join("fixtures/mic.raw");
    fs::write(&mic, vec![0u8; 64000]).unwrap();
    let quiet = d.post("/voice/listen", json!({}), 422);
    assert_eq!(quiet["code"], "no_speech");
    fs::write(&mic, []).unwrap();
    assert_eq!(
        d.post("/voice/listen", json!({}), 503)["code"],
        "no_microphone"
    );
    assert_eq!(seen.requests().len(), 1);

    // One listener at a time; Escape discards what was heard.
    fs::write(d.root.path().join("fixtures/mic.hold"), "").unwrap();
    assert_eq!(
        d.post("/voice/stop", json!({}), 200)["was_listening"],
        false
    );
    let first = {
        let (addr, token) = (d.addr().to_owned(), d.token.clone());
        thread::spawn(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into();
            let mut r = agent
                .post(format!("http://{addr}/voice/listen"))
                .header("Authorization", format!("Bearer {token}"))
                .send("{}")
                .unwrap();
            serde_json::from_slice::<Value>(&r.body_mut().read_to_vec().unwrap()).unwrap()
        })
    };
    let deadline = Instant::now() + Duration::from_secs(4);
    while log(&d, "pw-record").lines().count() < 4 {
        assert!(Instant::now() < deadline, "recording did not start");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(d.post("/voice/listen", json!({}), 409)["code"], "busy");
    assert_eq!(
        d.post("/sound/preview", json!({"event":"open","theme":"pip"}), 409)["code"],
        "busy"
    );
    let stop = Instant::now();
    assert_eq!(
        d.post("/voice/stop", json!({"discard":true}), 200)["was_listening"],
        true
    );
    assert_eq!(
        first.join().unwrap(),
        json!({"ok":true,"text":"","discarded":true})
    );
    assert!(
        stop.elapsed() < Duration::from_secs(5),
        "the stalled recorder must be stopped"
    );
    assert_eq!(
        d.post("/voice/stop", json!({}), 200)["was_listening"],
        false
    );
    assert_eq!(seen.requests().len(), 1);

    // The Test button checks unsaved fields with half a second of silence.
    let checked = d.post(
        "/voice/check",
        json!({"voice":{"input_engine":"service","base_url":format!("{service}/v1"),"api_key":null,"enabled":false,"model":"whisper","language":"de"}}),
        200,
    );
    assert_eq!(checked, json!({"ok":true}));
    let (_, headers, body) = seen.requests().pop().unwrap();
    assert!(
        headers.contains("Bearer Speech-Key"),
        "the saved key stays with its address"
    );
    assert!(String::from_utf8_lossy(&body).contains("name=\"model\"\r\n\r\nwhisper"));
    let bad = d.post("/voice/check", json!({"voice":{"language":"German"}}), 400);
    assert_eq!(bad["code"], "invalid");
    let unset = d.post("/voice/check", json!({"voice":{"base_url":""}}), 400);
    assert_eq!(unset["code"], "not_set_up");
    let online = d.post(
        "/voice/check",
        json!({"voice":{"base_url":"http://127.0.0.1:1/v1"}}),
        502,
    );
    assert_eq!(online["code"], "service");
    assert_eq!(
        d.post("/voice/prepare", json!({"size":"huge"}), 400),
        json!({"ok":false,"code":"speech_setup","error":"Choose Whisper Tiny or Base."})
    );
}

#[test]
fn find_on_device_dictation_and_local_only() {
    let root = make_root();
    fakes(root.path());
    script(
        root.path(),
        "whisper-cli",
        r#"echo "$@" >> ROOT/log/whisper
echo " heard on device ""#,
    );
    let (service, _) = transcriber(&["found"]);
    let model = root.path().join("ggml-tiny.bin");
    fs::write(&model, "weights").unwrap();
    let config = json!({"agent":{"local_only":true},
        "models":{"Local":{"provider":"openai_compatible","model":"m","base_url":format!("{service}/v1")}},
        "voice":{"enabled":true,"input_engine":"whisper_cli","whisper_model":model,"language":"en"}});
    let d = launch(root, config, None);
    assert_eq!(
        d.post("/voice/listen", json!({}), 200),
        json!({"ok":true,"text":"heard on device"})
    );
    let args = log(&d, "whisper");
    assert!(
        args.starts_with(&format!("-m {} -nt -np -l en -f ", model.display())),
        "{args}"
    );
    assert!(args.trim_end().ends_with(".wav"));
    let runtime = d.root.path().join("runtime/happy-bot");
    assert!(
        !fs::read_dir(&runtime)
            .unwrap()
            .flatten()
            .any(|e| e.path().extension().is_some_and(|x| x == "wav")),
        "the recording is removed"
    );
    assert_eq!(
        d.post("/voice/find", json!({}), 200),
        json!({"ok":true,"base_url":format!("{service}/v1")})
    );
    let online = d.post(
        "/voice/check",
        json!({"voice":{"base_url":"https://speech.example.com/v1"}}),
        403,
    );
    assert_eq!(online["code"], "local_only");
    let prepare = d.post("/voice/prepare", json!({"size":"tiny"}), 400);
    assert!(
        prepare["error"].as_str().unwrap().contains("Local only"),
        "{prepare}"
    );
}

#[test]
fn read_aloud_speaks_with_piper_and_stops() {
    let root = make_root();
    fakes(root.path());
    let voices = root.path().join("data/happy-bot/voices/en_US-pack-medium");
    fs::create_dir_all(&voices).unwrap();
    let model = voices.join("en_US-pack-medium.onnx");
    fs::write(&model, "model").unwrap();
    fs::write(
        voices.join("en_US-pack-medium.onnx.json"),
        r#"{"num_speakers":3}"#,
    )
    .unwrap();
    let config = json!({"voice":{"speech_engine":"piper","piper_model":model,"piper_speaker":2}});
    let d = launch(root, config, None);
    assert_eq!(
        d.get("/speech/voices?engine=piper"),
        json!({"voices":[model.to_str().unwrap()]})
    );
    let system = d.get("/speech/voices");
    assert_eq!(system["ready"], false);
    assert_eq!(
        system["problem"],
        "Install Speech Dispatcher to use this voice."
    );
    let job = d.post("/speech/read", json!({"text":"- **Bold** item"}), 200)["job"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(finished(&d, &job), json!({"playing":false}));
    assert_eq!(log(&d, "piper-input"), "Bold item.");
    let args = log(&d, "piper");
    assert!(
        args.starts_with(&format!(
            "--model {} --speaker 2 --output_file ",
            model.display()
        )),
        "{args}"
    );
    assert!(log(&d, "pw-play").trim_end().ends_with("reply.wav"));
    assert_eq!(
        d.post("/speech/read", json!({"text":"  "}), 400),
        json!({"ok":false,"code":"speech","error":"Choose a reply to read."})
    );

    fs::write(d.root.path().join("fixtures/play.hold"), "").unwrap();
    let long = d.post("/speech/read", json!({"text":"Long"}), 200)["job"]
        .as_str()
        .unwrap()
        .to_owned();
    let second = d.post("/speech/read", json!({"text":"Again"}), 400);
    assert_eq!(
        second["error"],
        "Stop the current reading before starting another."
    );
    assert_eq!(
        d.post("/speech/stop", json!({"job":"another"}), 200),
        json!({"ok":true})
    );
    assert_eq!(
        d.get(&format!("/speech/status?job={long}"))["playing"],
        true
    );
    d.post("/speech/stop", json!({"job":long}), 200);
    assert_eq!(finished(&d, &long), json!({"playing":false}));
    assert_eq!(
        d.get("/speech/status?job=unknown"),
        json!({"playing":false})
    );
}

fn catalog_entry(code: &str, name: &str, quality: &str, md5: &str) -> Value {
    let (family, _) = code.split_once('_').unwrap();
    let base = format!("{family}/{code}/test/medium/en_US-test-medium");
    json!({"name":name,"quality":quality,"num_speakers":1,"speaker_id_map":{},
        "language":{"code":code,"family":family,"name_english":"English","country_english":"Somewhere"},
        "files":{format!("{base}.onnx").replace("en_US-test-medium.onnx", &format!("{code}-{name}-{quality}.onnx")):{"size_bytes":16,"md5_digest":md5},
                 format!("{base}.onnx.json").replace("en_US-test-medium.onnx", &format!("{code}-{name}-{quality}.onnx")):{"size_bytes":19,"md5_digest":"e319ed3f90517dde392bf7ca61fddbb0"}}})
}
fn mirror() -> (String, Seen) {
    let catalog = json!({
        "en_US-test-medium":catalog_entry("en_US","test","medium","98c34acdd36be153184d009520fa4d40"),
        "en_GB-broken-low":catalog_entry("en_GB","broken","low","00000000000000000000000000000000"),
    });
    serve(Box::new(move |path, _| {
        let reply = |b: &[u8]| (200, "application/octet-stream".to_owned(), b.to_vec());
        if path == "/voices/voices.json" {
            reply(catalog.to_string().as_bytes())
        } else if path.starts_with("/voices/") && path.ends_with(".onnx") {
            reply(b"onnx-model-bytes")
        } else if path.starts_with("/voices/") && path.ends_with(".onnx.json") {
            reply(br#"{"num_speakers": 1}"#)
        } else if path == "/samples/en/en_US/test/medium/speaker_0.mp3" {
            reply(b"ID3 sample")
        } else {
            (404, "text/plain".into(), vec![])
        }
    }))
}

#[test]
fn piper_catalog_download_sample_and_setup() {
    let (address, seen) = mirror();
    let root = make_root();
    fakes(root.path());
    let d = launch(root, json!({}), Some(&address));
    let listed = d.get("/speech/catalog?locale=en_US.UTF-8");
    assert_eq!(listed["ok"], true);
    assert_eq!(listed["recommended"], "en_US-test-medium");
    assert_eq!(listed["language"], "en");
    assert_eq!(listed["voices"][1]["downloaded"], false);
    assert_eq!(listed["voices"][1]["bytes"], 35);
    let choices = d.post("/speech/piper-voices", json!({"locale":"en_GB"}), 200);
    assert_eq!(choices["recommended"], "en_GB-broken-low");
    let path = d.post(
        "/speech/piper-voices",
        json!({"voice":"en_US-test-medium"}),
        200,
    )["path"]
        .as_str()
        .unwrap()
        .to_owned();
    let data = d
        .root
        .path()
        .join("data/happy-bot/voices/en_US-test-medium");
    assert_eq!(path, data.join("en_US-test-medium.onnx").to_str().unwrap());
    assert_eq!(fs::read(&path).unwrap(), b"onnx-model-bytes");
    assert_eq!(
        d.get("/speech/catalog?locale=en_US")["voices"][1]["downloaded"],
        true
    );
    let broken = d.post(
        "/speech/piper-voices",
        json!({"voice":"en_GB-broken-low"}),
        400,
    );
    assert!(
        broken["error"].as_str().unwrap().contains("incomplete"),
        "{broken}"
    );
    assert!(
        !d.root
            .path()
            .join("data/happy-bot/voices/en_GB-broken-low")
            .exists()
    );
    assert_eq!(
        d.post("/speech/piper-voices", json!({"voice":"../x"}), 400)["error"],
        "Choose a voice from the Piper catalog."
    );

    let sample = d.post("/speech/sample", json!({"voice":"en_US-test-medium"}), 200);
    finished(&d, sample["job"].as_str().unwrap());
    assert!(log(&d, "pw-play").trim_end().ends_with("sample.mp3"));
    assert!(
        seen.requests()
            .iter()
            .any(|r| r.0.ends_with("speaker_0.mp3"))
    );
    let speaker = d.post(
        "/speech/sample",
        json!({"voice":"en_US-test-medium","speaker":3}),
        400,
    );
    assert_eq!(speaker["error"], "Choose one of this voice's speakers.");

    let done = d.post("/speech/setup", json!({"locale":"en_US"}), 200);
    assert_eq!(done["voice"], "en_US-test-medium");
    assert_eq!(done["settings"]["voice"]["speech_engine"], "piper");
    assert_eq!(done["settings"]["voice"]["piper_model"], path.as_str());
    assert_eq!(
        log(&d, "piper-input"),
        "Hello. This is your Happy Bot reading voice."
    );
    let saved: Value = serde_json::from_slice(
        &fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["voice"]["piper_model"], path.as_str());
}

#[test]
fn local_only_refuses_every_download() {
    let (address, seen) = mirror();
    let root = make_root();
    fakes(root.path());
    let d = launch(root, json!({"agent":{"local_only":true}}), Some(&address));
    assert_eq!(
        d.post("/speech/setup", json!({"locale":"en_US"}), 403)["code"],
        "local_only"
    );
    assert_eq!(
        d.post("/speech/piper-voices", json!({"locale":"en"}), 403)["code"],
        "local_only"
    );
    assert_eq!(
        d.post("/speech/sample", json!({"voice":"en_US-test-medium"}), 403)["code"],
        "local_only"
    );
    assert!(seen.requests().is_empty());
    let (status, body) = d.raw(
        "GET",
        "/speech/catalog",
        d.addr(),
        &format!("Authorization: Bearer {}\r\n", d.token),
    );
    assert_eq!((status, body["code"].as_str()), (403, Some("local_only")));
    // Hands-free installs nothing while Local only is on.
    let d2 = {
        let root = make_root();
        fakes(root.path());
        launch(
            root,
            json!({"agent":{"local_only":true},"voice":{"enabled":true}}),
            None,
        )
    };
    let view = d2.post("/voice/hands-free", json!({"on":true}), 200);
    assert_eq!(view["job"]["state"], "working");
    let deadline = Instant::now() + Duration::from_secs(5);
    let failed = loop {
        let view = d2.get("/voice/hands-free");
        if view["job"]["state"] != "working" {
            break view;
        }
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(failed["job"]["state"], "failed");
    assert!(
        failed["job"]["error"]
            .as_str()
            .unwrap()
            .contains("Local only"),
        "{failed}"
    );
    assert_eq!(failed["on"], false);
}

/// A finished Vosk environment and model whose worker says "wake" once
/// `fixtures/wake` appears, then waits like the real one.
fn wake_fixture(root: &Path) {
    let env = root.join("data/happy-bot/features/environments/vosk==0.3.45");
    fs::create_dir_all(env.join("bin")).unwrap();
    fs::write(env.join(".ready"), "").unwrap();
    let python = env.join("bin/python");
    fs::write(
        &python,
        format!(
            "#!/bin/sh\necho \"$4 $5\" >> {root}/log/wake\nwhile [ ! -e {root}/fixtures/wake ]; do /usr/bin/sleep 0.05; done\n/usr/bin/rm {root}/fixtures/wake\necho wake\nexec /usr/bin/cat > /dev/null\n",
            root = root.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o700)).unwrap();
    let model = root.join("data/happy-bot/features/wake/vosk-model-small-en-us-0.15/am");
    fs::create_dir_all(&model).unwrap();
    fs::write(model.join("final.mdl"), "model").unwrap();
}
fn hands_free(d: &Daemon, until: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let view = d.get("/voice/hands-free");
        if until(&view) {
            return view;
        }
        assert!(Instant::now() < deadline, "{view}");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn hands_free_listens_converses_and_switches_off() {
    let (service, seen) = transcriber(&["what time is it", "stop"]);
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let model_url = format!("http://{}/v1", model.local_addr().unwrap());
    let root = make_root();
    fakes(root.path());
    wake_fixture(root.path());
    let d = launch(
        root,
        json!({"voice":{"enabled":false,"base_url":format!("{service}/v1")},
               "models":{"bot":{"model":"m","provider":"openai_compatible","base_url":model_url,"context_window":16384}},
               "model_order":["bot"]}),
        None,
    );
    let idle = d.get("/voice/hands-free");
    assert_eq!(
        idle,
        json!({"ok":true,"on":false,"installed":true,"listening":false,"talking":false,
               "job":{"state":"idle","step":"","error":""},"problem":""})
    );
    let refused = d.post("/voice/hands-free", json!({"on":true}), 400);
    assert_eq!(
        refused,
        json!({"ok":false,"error":"Set up voice typing first: it hears what you ask."})
    );
    let mut settings = d.get("/settings")["settings"].clone();
    settings["voice"]["enabled"] = true.into();
    d.put_speech_settings(&settings);
    d.post("/voice/hands-free", json!({"on":true}), 200);
    let on = hands_free(&d, |v| {
        v["job"]["state"] == "done" && v["listening"] == true
    });
    assert_eq!(on["on"], true);
    assert!(logged(
        &d,
        "wake",
        "vosk-model-small-en-us-0.15 hey happy bot"
    ));

    // The model answers the one request; the follow-up "stop" ends it.
    let answered = thread::spawn(move || {
        let mut stream = super::model_connection(&model, Duration::from_secs(20));
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut size = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                size = v.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; size];
        reader.read_exact(&mut body).unwrap();
        let row = json!({"choices":[{"delta":{"content":"It is noon."},"finish_reason":"stop"}]});
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {row}\n\ndata: [DONE]\n\n").unwrap();
        String::from_utf8(body).unwrap()
    });
    fs::write(d.root.path().join("fixtures/wake"), "").unwrap();
    let asked = answered.join().unwrap();
    assert!(asked.contains("what time is it"), "{asked}");
    hands_free(&d, |v| v["talking"] == false && seen.requests().len() >= 2);
    assert_eq!(seen.requests().len(), 2);

    let off = d.post("/voice/hands-free", json!({"on":false}), 200);
    assert_eq!(
        (off["on"].clone(), off["listening"].clone()),
        (json!(false), json!(false))
    );
    let saved: Value = serde_json::from_slice(
        &fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["voice"]["hands_free"], false);
    assert_eq!(
        d.post("/voice/hands-free/stop", json!({}), 200)["talking"],
        false
    );
}

impl Daemon {
    fn put_speech_settings(&self, settings: &Value) {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .build()
            .into();
        let mut reply = agent
            .put(format!("http://{}/settings", self.addr()))
            .header("Authorization", format!("Bearer {}", self.token))
            .header("Content-Type", "application/json")
            .send(json!({"settings":settings}).to_string())
            .unwrap();
        let status = reply.status().as_u16();
        let body = reply.body_mut().read_to_string().unwrap();
        assert_eq!(status, 200, "{body}");
    }
}
