//! A loopback stand-in for every image service and the private chat model,
//! plus the fake desktop programs and isolated daemon launch shared by the
//! picture and wallpaper contract tests.
//!
//! One loopback fixture plays every image service (the OpenAI images API with
//! an optional bearer key, ComfyUI and AUTOMATIC1111) and a private chat model
//! that writes descriptions, answers the lettering and family-safe questions
//! and calls `make_picture`. `systemctl`, `wl-copy`, `qdbus6` and
//! `plasma-apply-wallpaperimage` are shell fakes in the test's `bin`, writing
//! what they were asked into the test's home. No hosted service, real unit,
//! clipboard or wallpaper is touched, and the picture catalog is marked fresh
//! before the daemon starts (unless the test's setup wrote its own), so
//! nothing is fetched. `broken` makes the images API fail, and `launch_with`
//! passes extra environment such as `HAPPY_BOT_PICTURE_UPDATE_DELAY`.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// A 1x1 PNG.
pub(super) const PNG: &[u8] = b"\x89PNG\x0d\x0a\x1a\x0a\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\x0dIDATx\x9cc\xf8\xdf\xc0\xf0\x1f\x00\x06\x80\x02\x7f\x10L\x1b\xe1\x00\x00\x00\x00IEND\xaeB`\x82";

#[derive(Clone, Default)]
pub(super) struct Fixture {
    pub(super) port: u16,
    log: Arc<Mutex<Vec<Value>>>,
    /// When set, `/v1/*` needs this key file's contents as a bearer token.
    pub(super) key: Arc<Mutex<Option<PathBuf>>>,
    /// When set, `/v1/models` answers only once this file exists.
    pub(super) up: Arc<Mutex<Option<PathBuf>>>,
    /// When true, the images API fails, as a broken generator build would.
    pub(super) broken: Arc<std::sync::atomic::AtomicBool>,
}
impl Fixture {
    pub(super) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let fixture = Fixture {
            port: listener.local_addr().unwrap().port(),
            ..Default::default()
        };
        let served = fixture.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let f = served.clone();
                thread::spawn(move || f.serve(stream));
            }
        });
        fixture
    }
    pub(super) fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
    pub(super) fn requests(&self, path: &str) -> Vec<Value> {
        let log = self.log.lock().unwrap();
        log.iter()
            .filter(|r| r["path"].as_str().unwrap().starts_with(path))
            .cloned()
            .collect()
    }
    fn serve(&self, mut stream: TcpStream) {
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut parts = line.split_whitespace();
        let (method, path) = (
            parts.next().unwrap_or("").to_owned(),
            parts.next().unwrap_or("").to_owned(),
        );
        let (mut size, mut auth, mut kind) = (0, String::new(), String::new());
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            let header = header.trim_end();
            if header.is_empty() {
                break;
            }
            let (name, value) = header.split_once(':').unwrap();
            match name.to_lowercase().as_str() {
                "content-length" => size = value.trim().parse().unwrap(),
                "authorization" => auth = value.trim().to_owned(),
                "content-type" => kind = value.trim().to_owned(),
                _ => {}
            }
        }
        let mut body = vec![0; size];
        reader.read_exact(&mut body).unwrap();
        let text = String::from_utf8_lossy(&body).into_owned();
        self.log
            .lock()
            .unwrap()
            .push(json!({"method":method,"path":path,"auth":auth,"type":kind,"body":text}));
        let key = self.key.lock().unwrap().clone();
        let guarded = path.starts_with("/v1/images") || path == "/v1/models";
        if guarded
            && let Some(file) = key
            && auth
                != format!(
                    "Bearer {}",
                    fs::read_to_string(file).unwrap_or_default().trim()
                )
        {
            return reply(
                &mut stream,
                401,
                "application/json",
                br#"{"error":{"message":"wrong key"}}"#,
            );
        }
        let b64 = STANDARD.encode(PNG);
        let picture = json!({"data":[{"b64_json":b64}]}).to_string();
        match (method.as_str(), path.as_str()) {
            ("GET", "/v1/models") => {
                let down = self.up.lock().unwrap().clone().is_some_and(|flag| !flag.exists());
                if down {
                    return reply(&mut stream, 503, "text/plain", b"starting");
                }
                reply(&mut stream, 200, "application/json", br#"{"data":[{"id":"sd"}]}"#)
            }
            ("POST", "/v1/images/generations" | "/v1/images/edits")
                if self.broken.load(std::sync::atomic::Ordering::Relaxed) =>
            {
                reply(&mut stream, 500, "text/plain", b"crashed")
            }
            ("POST", "/v1/images/generations" | "/v1/images/edits") => {
                reply(&mut stream, 200, "application/json", picture.as_bytes())
            }
            ("POST", "/v1/chat/completions") => self.chat(&mut stream, &text),
            ("GET", "/system_stats") => reply(&mut stream, 200, "application/json", b"{}"),
            ("GET", "/object_info/CheckpointLoaderSimple") => reply(
                &mut stream,
                200,
                "application/json",
                br#"{"CheckpointLoaderSimple":{"input":{"required":{"ckpt_name":[["sd15.safetensors"]]}}}}"#,
            ),
            ("POST", "/prompt") => reply(&mut stream, 200, "application/json", br#"{"prompt_id":"job1"}"#),
            ("GET", "/history/job1") => reply(
                &mut stream,
                200,
                "application/json",
                br#"{"job1":{"outputs":{"7":{"images":[{"filename":"a.png","subfolder":"","type":"output"}]}}}}"#,
            ),
            ("GET", p) if p.starts_with("/view?") => reply(&mut stream, 200, "image/png", PNG),
            ("GET", "/sdapi/v1/sd-models") => reply(&mut stream, 200, "application/json", br#"[{"title":"x"}]"#),
            ("POST", "/sdapi/v1/txt2img") => {
                let body = json!({"images":[b64]}).to_string();
                reply(&mut stream, 200, "application/json", body.as_bytes())
            }
            _ => reply(&mut stream, 404, "text/plain", b"missing"),
        }
    }
    /// The private chat model: picture questions get fixed answers; a chat
    /// turn calls `make_picture` once, then answers.
    fn chat(&self, stream: &mut TcpStream, text: &str) {
        let body: Value = serde_json::from_str(text).unwrap();
        let messages = body["messages"].as_array().unwrap();
        let system = messages[0]["content"].as_str().unwrap_or_default();
        let user = messages.iter().rev().find(|m| m["role"] == "user").unwrap()["content"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let said = if system.starts_with("You write descriptions for a picture generator") {
            Some("\"A red fox in deep snow, soft winter light\"".to_owned())
        } else if system.contains("family-friendly picture maker") {
            Some(
                if user.contains("dragon battle") {
                    "UNSAFE"
                } else {
                    "SAFE"
                }
                .into(),
            )
        } else if system.contains("explicitly asks for words") {
            Some(if user.contains("sign") { "YES" } else { "NO" }.into())
        } else if messages.iter().any(|m| m["role"] == "tool") {
            Some("Here it is.".into())
        } else {
            None
        };
        let row = match said {
            Some(words) => json!({"choices":[{"delta":{"content":words},"finish_reason":"stop"}]}),
            None => {
                json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"make_picture",
                "arguments":json!({"prompt":"a lighthouse at dusk","size":"tall"}).to_string()}}]},"finish_reason":"tool_calls"}]})
            }
        };
        let events = format!("data: {row}\n\ndata: [DONE]\n\n");
        reply(stream, 200, "text/event-stream", events.as_bytes());
    }
}
pub(super) fn reply(stream: &mut TcpStream, status: u16, kind: &str, body: &[u8]) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(body);
}

pub(super) fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\nPATH=/usr/bin:/bin\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
/// Fake desktop programs that write into `$HOME`.
pub(super) fn fakes(root: &Path) {
    script(
        root,
        "systemctl",
        r#"echo "$*" >> "$HOME/systemctl.log"
case "$*" in
  *FragmentPath*) echo "$XDG_CONFIG_HOME/systemd/user/$5" ;;
  *is-active*) if [ -e "$HOME/started" ]; then echo active; else echo inactive; exit 3; fi ;;
  *" start "*|*" restart "*) touch "$HOME/started" ;;
esac"#,
    );
    script(
        root,
        "wl-copy",
        r#"cat > "$HOME/clipboard"; echo "$*" > "$HOME/clipboard.args""#,
    );
    script(
        root,
        "plasma-apply-wallpaperimage",
        r#"echo "$1" >> "$HOME/applied"
printf '{"plugin":"org.kde.image","image":"%s","folders":"","interval":""}' "$1" > "$HOME/wallpaper.json""#,
    );
    script(
        root,
        "qdbus6",
        r#"case "$4" in
  *"writeConfig('SlidePaths'"*) echo "$4" > "$HOME/slideshow.js"; echo org.kde.slideshow ;;
  *readConfig*) cat "$HOME/wallpaper.json" 2>/dev/null || echo '{}' ;;
esac"#,
    );
}
pub(super) fn launch(config: Value, setup: impl FnOnce(&Path)) -> Daemon {
    launch_with(config, setup, &[])
}
/// `launch` with extra environment, such as the update loop's first delay.
pub(super) fn launch_with(
    config: Value,
    setup: impl FnOnce(&Path),
    env: &[(&str, &str)],
) -> Daemon {
    let root = make_root();
    let home = root.path().join("home");
    fs::create_dir_all(&home).unwrap();
    fakes(root.path());
    setup(root.path());
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let mut cmd = command(root.path(), "0");
    cmd.env("HOME", &home)
        .env("XDG_DATA_DIRS", root.path().join("share"))
        .envs(env.iter().copied());
    let saved = root.path().join("runtime/happy-bot/picture-catalog.json");
    if !saved.exists() {
        // Marked fresh, so GET /pictures never fetches the published list.
        let catalog = json!({"source":"bundled","checked_at":chrono::Utc::now().timestamp()});
        fs::create_dir_all(saved.parent().unwrap()).unwrap();
        fs::write(&saved, catalog.to_string()).unwrap();
        fs::set_permissions(saved.parent().unwrap(), fs::Permissions::from_mode(0o700)).unwrap();
    }
    Daemon::start_command(root, cmd)
}
pub(super) fn home(d: &Daemon) -> PathBuf {
    d.root.path().join("home")
}
pub(super) fn saved(d: &Daemon) -> Value {
    serde_json::from_slice(&fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap())
        .unwrap()
}
pub(super) fn slow_get(d: &Daemon, path: &str) -> Value {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut r = agent
        .get(format!("http://{}{path}", d.addr()))
        .header("Authorization", format!("Bearer {}", d.token))
        .call()
        .unwrap();
    serde_json::from_slice(&r.body_mut().read_to_vec().unwrap()).unwrap()
}
pub(super) fn finished(d: &Daemon, path: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let v = d.get(path);
        if v["state"] != "working" {
            return v;
        }
        assert!(Instant::now() < deadline, "{path} did not finish: {v}");
        thread::sleep(Duration::from_millis(30));
    }
}
pub(super) fn ask(d: &Daemon, args: Value) -> impl Iterator<Item = Value> + use<> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let res = agent
        .post(format!("http://{}/ask", d.addr()))
        .header("Authorization", format!("Bearer {}", d.token))
        .header("Content-Type", "application/json")
        .send(args.to_string())
        .unwrap();
    BufReader::new(res.into_body().into_reader())
        .lines()
        .filter_map(|row| serde_json::from_str::<Value>(row.unwrap().strip_prefix("data: ")?).ok())
}
pub(super) fn private_model(f: &Fixture) -> Value {
    json!({"provider":"openai_compatible","model":"local","base_url":format!("{}/v1",f.url()),"context_window":16384})
}
