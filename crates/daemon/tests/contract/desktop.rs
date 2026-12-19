//! Desktop tools driven through real assistant turns against mock services.
//!
//! Each scenario starts a private `dbus-daemon` at the fixture bus address the
//! daemon is given, with no service activation, then `fixtures/desktop/services.py`
//! (mock KWin, Activity Manager, AT-SPI, RemoteDesktop portal, notification server
//! and screen saver) and fake `qdbus6`, `spectacle` and `wl-paste` programs on PATH.
//! KWin and Plasma scripts run unchanged in `fixtures/desktop/kwin.js`. A scripted
//! model calls one tool per turn; assertions read the mock state file back
//! independently of the tool's reply. Nothing reaches the user's session. The suite
//! is skipped, with a note, when dbus-daemon, Node.js or PyGObject is missing.
//! This file is the harness and fixture; the scenarios are in `desktop_windows.rs`
//! (windows, workspaces, layouts, panels, widgets) and `desktop_gui.rs` (GUI,
//! typing consent, browser, notifications and screen tools).
use super::*;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
    process::Child as Process,
};

pub(super) struct Desktop {
    bus: Process,
    services: Process,
    state: std::path::PathBuf,
}
impl Drop for Desktop {
    fn drop(&mut self) {
        for p in [&mut self.services, &mut self.bus] {
            let _ = p.kill();
            let _ = p.wait();
        }
    }
}
impl Desktop {
    pub(super) fn read(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.state).unwrap()).unwrap()
    }
    pub(super) fn edit(&self, f: impl FnOnce(&mut Value)) {
        let mut v = self.read();
        f(&mut v);
        fs::write(&self.state, v.to_string()).unwrap();
    }
}
fn which(name: &str) -> Option<String> {
    let out = Command::new("sh")
        .args(["-c", &format!("command -v {name}")])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
fn fixture(name: &str) -> String {
    format!(
        "{}/tests/fixtures/desktop/{name}",
        env!("CARGO_MANIFEST_DIR")
    )
}
fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}
fn node(id: &str, role: &str, name: &str, extra: Value) -> Value {
    let mut n = json!({"id":id,"role":role,"name":name,"states":["showing","enabled","sensitive"],"children":[]});
    for (k, v) in extra.as_object().unwrap() {
        n[k] = v.clone();
    }
    n
}
fn initial(root: &Path) -> Value {
    let window = |id: &str, caption: &str, class: &str, pid: Value, x: i64| {
        json!({"id":id,"caption":caption,"resourceClass":class,"pid":pid,"x":x,"y":80,"width":700,"height":500,
            "normalWindow":true,"output":"DP-1","desktops":["d1"]})
    };
    let mut kwrite = window(
        "{t1}",
        "Untitled — KWrite",
        "org.kde.kwrite",
        json!("mock"),
        300,
    );
    kwrite["prompt"] = json!(true);
    let save = node(
        "save",
        "push button",
        "Save",
        json!({"actions":["press"],"on_press":[{"kind":"write_file","path":root.join("saved.txt"),"text":"saved by the app"}]}),
    );
    let delete = node(
        "delete",
        "push button",
        "Delete All",
        json!({"actions":["press"]}),
    );
    let mut address = node(
        "address",
        "entry",
        "Address",
        json!({"editable":true,"text":""}),
    );
    address["states"] = json!(["showing", "enabled", "sensitive", "focused"]);
    let password = node(
        "secret",
        "password text",
        "Password",
        json!({"editable":true,"text":"hunter2"}),
    );
    let editor = node(
        "kw-frame",
        "frame",
        "Untitled — KWrite",
        json!({"children":[save,delete,address,password]}),
    );
    let tab = |id: &str, title: &str, docs: Value| {
        node(
            id,
            "page tab",
            title,
            json!({"actions":["switch"],"group":"tabs","on_press":[{"kind":"select","documents":docs}]}),
        )
    };
    let close = |id: &str, ids: Value| {
        node(
            id,
            "push button",
            "Close tab",
            json!({"actions":["press"],"on_press":[{"kind":"remove","ids":ids}]}),
        )
    };
    let mut inbox = tab(
        "tab1",
        "Inbox - Mail - Memory usage - 24.3 MB",
        json!({"doc1":true,"doc2":false}),
    );
    inbox["states"] = json!(["showing", "enabled", "sensitive", "selected"]);
    let mut search = node(
        "search",
        "entry",
        "Search mail",
        json!({"editable":true,"text":""}),
    );
    search["states"] = json!(["showing", "enabled"]);
    let mut page_password = node(
        "pagepass",
        "password text",
        "Account password",
        json!({"editable":true,"text":""}),
    );
    page_password["states"] = json!(["showing", "enabled", "focused"]);
    let doc1 = node(
        "doc1",
        "document web",
        "Inbox",
        json!({"url":"https://mail.example/inbox","text":"Inbox\u{fffc}","children":[
            node("p1","paragraph","",json!({"text":"Two unread messages","children":[]})), search, page_password]}),
    );
    let mut doc2 = node(
        "doc2",
        "document web",
        "Cats",
        json!({"url":"https://video.example/cats","text":"Cats video"}),
    );
    doc2["states"] = json!(["enabled"]);
    let browser = node(
        "ff-frame",
        "frame",
        "Mozilla Firefox",
        json!({"children":[inbox, close("c1", json!(["tab1","c1"])),
            tab("tab2","YouTube - Cats",json!({"doc1":false,"doc2":true})), close("c2", json!(["tab2","c2"])),
            tab("tab3","YouTube - Dogs",json!({})), close("c3", json!(["tab3","c3"])), doc1, doc2]}),
    );
    json!({
        "desktops":[{"id":"d1","name":"Desktop 1"},{"id":"d2","name":"Work"}],"current":"d1",
        "activities":{"list":[{"id":"act-1","name":"Default"}],"current":"act-1"},
        "color": 0x3366cc,
        "kwin":{"panel":44,"screens":[{"name":"DP-1","x":0,"y":0,"width":1920,"height":1080}],
            "windows":[window("{f1}","Mozilla Firefox","firefox",json!("mock"),100),
                window("{k1}","~ : bash — Konsole","org.kde.konsole",json!(4242),200),
                kwrite, window("{x1}","notes.txt — Kate","org.kde.kate",json!(4343),400)],
            "active":"{f1}","stacking":["{k1}","{t1}","{x1}","{f1}"],"showingDesktop":false},
        "plasma":{"nextWidget":100,"known":["org.kde.plasma.analogclock","org.kde.plasma.digitalclock","org.kde.plasma.notes"],
            "desktops":[{"id":1,"screen":0,"widgets":[{"id":7,"type":"org.kde.plasma.notes","config":{}}]}],
            "panels":[{"id":2,"screen":0,"location":"bottom","alignment":"center","height":44,"floating":true,
                "hiding":"none","lengthMode":"fill","widgets":[]}]},
        "atspi":[node("app-kwrite","application","org.kde.kwrite",json!({"children":[editor]})),
            node("app-ff","application","Firefox",json!({"children":[browser]}))],
        "portal":{"consent":"allow"},
        "screensaver":{"active":false,"seconds":0},
        "notifications":{"pending":[
            {"id":5,"app":"Thunderbird","summary":"New mail","body":"<b>Invoice</b> &amp; receipt","actions":["default","","del","Delete"],"hints":{"desktop-entry":"org.mozilla.Thunderbird"}},
            {"id":6,"app":"Discover","summary":"Updates","body":"3 updates","actions":[],"closed":true},
            {"id":7,"app":"Kate","summary":"Saved","body":"notes.txt","actions":["default",""],"closed":true,"hints":{"desktop-entry":"kate"}}]}
    })
}
pub(super) fn start() -> Option<(TcpListener, Daemon, Desktop)> {
    let (Some(dbus), Some(node), Some(python)) =
        (which("dbus-daemon"), which("node"), which("python3"))
    else {
        eprintln!("Skipping desktop tool scenarios: dbus-daemon, node or python3 is missing.");
        return None;
    };
    let gi = Command::new(&python)
        .args(["-c", "import gi; gi.require_version('Gio','2.0')"])
        .status();
    if !gi.is_ok_and(|s| s.success()) {
        eprintln!("Skipping desktop tool scenarios: PyGObject is missing.");
        return None;
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let root = make_root();
    let r = root.path().to_owned();
    let config = r.join("bus.conf");
    fs::write(&config, format!(r#"<busconfig><type>session</type><listen>unix:path={}/fixture-bus</listen><auth>EXTERNAL</auth><policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#, r.display())).unwrap();
    let bus = Command::new(dbus)
        .args(["--nofork", "--nopidfile", "--config-file"])
        .arg(&config)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let address = format!("unix:path={}/fixture-bus", r.display());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !r.join("fixture-bus").exists() {
        assert!(Instant::now() < deadline, "private bus did not start");
        thread::sleep(Duration::from_millis(20));
    }
    let state = r.join("desktop.json");
    fs::write(&state, initial(&r).to_string()).unwrap();
    let mut services = Command::new(&python)
        .arg(fixture("services.py"))
        .arg(&state)
        .arg(fixture("kwin.js"))
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", &address)
        .env("PATH", "/usr/bin:/bin")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(services.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line.trim(), "ready");
    script(
        &r,
        "qdbus6",
        &format!(
            r#"f=$(/usr/bin/mktemp); printf %s "$4" >"$f"; out=$({node} {} plasma {} "$f"); /usr/bin/rm -f "$f"
printf %s "$out" | {python} -c 'import json,sys; v=json.load(sys.stdin); print(v["printed"]); sys.exit(1 if v["error"] else 0)'"#,
            fixture("kwin.js"),
            state.display()
        ),
    );
    script(
        &r,
        "spectacle",
        r#"for a; do last=$a; done; [ "$1" = -b ] && printf PNG >"$last"; exit 0"#,
    );
    fs::write(
        r.join("config/user-dirs.dirs"),
        format!("XDG_PICTURES_DIR=\"{}/Pictures\"\n", r.display()),
    )
    .unwrap();
    script(&r, "wl-paste", r#"printf 'highlighted words'"#);
    let config = json!({"models":{"bot":{"model":"small","provider":"openai_compatible","base_url":format!("http://{}/v1",listener.local_addr().unwrap()),"api_key":"Secret-Model-Key","context_window":16384}},"model_order":["bot"]});
    fs::write(r.join("config/happy-bot/config.json"), config.to_string()).unwrap();
    let mut cmd = command(&r, "0");
    cmd.env("XDG_CURRENT_DESKTOP", "KDE");
    let d = Daemon::start_command(root, cmd);
    let desktop = Desktop {
        bus,
        services,
        state,
    };
    // The notification watcher registers asynchronously after startup.
    let deadline = Instant::now() + Duration::from_secs(5);
    while desktop.read()["notifications"]["watcher"].is_null() {
        assert!(Instant::now() < deadline, "watcher did not register");
        thread::sleep(Duration::from_millis(20));
    }
    Some((listener, d, desktop))
}
pub(super) fn accept(listener: &TcpListener) -> (TcpStream, Value) {
    listener.set_nonblocking(true).unwrap();
    let start = Instant::now();
    let mut stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "no model request"
        );
        thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false).unwrap();
    let mut reader = BufReader::new(&mut stream);
    let mut size = 0;
    for line in (&mut reader).lines() {
        let line = line.unwrap();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.to_lowercase().strip_prefix("content-length: ") {
            size = v.parse().unwrap();
        }
    }
    let mut body = vec![0; size];
    reader.read_exact(&mut body).unwrap();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    (stream, serde_json::from_slice(&body).unwrap())
}
/// One assistant turn in which the model calls `name`; returns the tool result event.
pub(super) fn call(
    d: &Daemon,
    model: &TcpListener,
    name: &str,
    args: Value,
    decision: Option<&str>,
) -> Value {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let res = agent
        .post(format!("http://{}/ask", d.addr()))
        .header("Authorization", format!("Bearer {}", d.token))
        .header("Content-Type", "application/json")
        .send(json!({"message": format!("Use {name}")}).to_string())
        .unwrap();
    let mut events = BufReader::new(res.into_body().into_reader())
        .lines()
        .filter_map(|row| serde_json::from_str::<Value>(row.unwrap().strip_prefix("data: ")?).ok());
    let (mut s, body) = accept(model);
    let offered: Vec<&str> = body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["function"]["name"].as_str())
        .collect();
    assert!(offered.contains(&name), "{name} not offered");
    let row = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_one","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]});
    write!(s, "data: {row}\n\ndata: [DONE]\n\n").unwrap();
    drop(s);
    if let Some(decision) = decision {
        let e = events
            .by_ref()
            .find(|v| v["type"] == "approval_required")
            .expect("approval requested");
        d.post("/approve", json!({"id":e["id"],"decision":decision}), 200);
    }
    let result = events
        .by_ref()
        .find(|v| v["type"] == "tool_result")
        .unwrap();
    if decision != Some("deny") {
        let (mut s, _) = accept(model);
        let row = json!({"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]});
        write!(s, "data: {row}\r\n\r\ndata: [DONE]\r\n\r\n").unwrap();
    }
    events.for_each(drop);
    result
}
pub(super) fn ok(result: &Value) -> String {
    assert_eq!(result["ok"], true, "{result}");
    result["text"].as_str().unwrap().to_owned()
}
pub(super) fn failed(result: &Value) -> String {
    assert_eq!(result["ok"], false, "{result}");
    result["text"].as_str().unwrap().to_owned()
}
pub(super) fn window<'a>(state: &'a Value, id: &str) -> &'a Value {
    state["kwin"]["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["id"] == id)
        .unwrap()
}
pub(super) fn geometry(w: &Value) -> [i64; 4] {
    ["x", "y", "width", "height"].map(|k| w[k].as_i64().unwrap())
}
