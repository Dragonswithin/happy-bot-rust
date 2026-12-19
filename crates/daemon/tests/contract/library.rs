//! Offline library routes against an isolated daemon: setup errors and codes,
//! a download from a loopback Kiwix fixture that puts the archive in use with
//! a sandboxed fake reader, search, the article views, the page server,
//! updates, the monthly timer units, removal and the timer's own job run
//! without a daemon.
//!
//! Nothing here contacts the internet or the user's systemd: Kiwix is a
//! thread serving listings, archives, sizes and checksums on 127.0.0.1
//! (`HAPPY_BOT_KIWIX_BASE`); `openzim-mcp`, `systemctl` and `notify-send` are
//! fakes on the daemon's `PATH`, the latter two recording their arguments. The
//! reader runs in the real bubblewrap sandbox, so it can only answer when the
//! archive folder inside Happy Bot's private data is shared with it. Archives
//! are real ZIM files written by `zim_fixture`.
use super::kiwix_fixture::Kiwix;
use super::zim_fixture::{Packing, Zim};
use super::*;

const BOOK: &str = "archlinux_en_all_maxi";
const READER: &str = r###"#!/usr/bin/python3
import base64, json, os, sys
def tool(data, error=False):
    return {"content": [{"type": "text", "text": json.dumps(data)}], "isError": error}
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    result = {}
    if m["method"] == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "1"}}
    elif m["method"] == "tools/list":
        result = {"tools": [{"name": n, "inputSchema": {"type": "object"}} for n in ("zim_query", "zim_search", "zim_get")]}
    else:
        a = m["params"]["arguments"]
        if not os.path.isfile(a.get("zim_file_path", "/")) or os.environ.get("OPENZIM_MCP_RATE_LIMIT__BURST_SIZE") != "600":
            result = tool({"error": "not_found", "message": "The reader cannot open " + a.get("zim_file_path", "")}, True)
        elif m["params"]["name"] == "zim_search" and a.get("mode") == "title":
            result = tool({"results": [{"path": "Pacman", "title": "Pacman"}] if a["query"].lower() in ("pacman", "earth") else []})
        elif m["params"]["name"] == "zim_search":
            result = tool({"results": [{"path": "Pacman_(Русский)", "title": "Pacman (Русский)", "snippet": "x"},
                                       {"path": "Category:Tools", "title": "Category:Tools", "snippet": ""},
                                       {"path": "Pacman", "title": "Pacman", "snippet": "## The **package** manager"}]})
        elif a["entry_path"] == "Old":
            html = b"<html><body><h1>Old</h1><p>From the <i>reader</i>.</p></body></html>"
            result = tool({"path": "Old", "title": "Old page", "mime_type": "text/html", "data": base64.b64encode(html).decode()})
        else:
            result = tool({"error": "entry_not_found", "message": "No such article"}, True)
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": result}), flush=True)
"###;

fn archive(dir: &Path, build: &str, note: &str) -> (String, Vec<u8>) {
    let name = format!("{BOOK}_{build}.zim");
    let page = format!(
        "<html><head><title>Pacman</title></head><body><h1>Pacman</h1><p>The <b>package</b> manager{note}.</p></body></html>"
    );
    let path = Zim::default()
        .file("Pacman", "text/html", page.as_bytes(), Packing::Zstd)
        .file("Old", "text/html", b"<p>packed as xz</p>", Packing::Xz)
        .file(
            "logo.png",
            "image/png",
            b"\x89PNG-logo-bytes",
            Packing::Plain,
        )
        .main("Pacman")
        .write(&dir.join(&name));
    (name, fs::read(path).unwrap())
}
fn tool(root: &Path, name: &str, script: &str) {
    let path = root.join("bin").join(name);
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}
fn launch(config: Value, base: &str) -> Daemon {
    let root = make_root();
    let p = root.path();
    fs::create_dir_all(p.join("home")).unwrap();
    tool(p, "openzim-mcp", READER);
    tool(
        p,
        "systemctl",
        &format!("#!/bin/sh\necho \"$*\" >> {}/systemctl.log\n", p.display()),
    );
    fs::write(p.join("config/happy-bot/config.json"), config.to_string()).unwrap();
    let mut cmd = command(p, "0");
    cmd.env("HOME", p.join("home"))
        .env("HAPPY_BOT_KIWIX_BASE", base);
    Daemon::start_command(root, cmd)
}
fn request(d: &Daemon, path: &str) -> (u16, Value) {
    let auth = format!("Authorization: Bearer {}\r\n", d.token);
    d.raw("GET", path, d.addr(), &auth)
}
fn settled(d: &Daemon) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let status = d.get("/library");
        let state = status["download"]["state"].as_str().unwrap().to_owned();
        if !matches!(
            state.as_str(),
            "downloading" | "checking_mirrors" | "verifying"
        ) {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "download did not finish: {status}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}
/// `(status, head, body)` of a page server address, with its own Host.
fn page(url: &str, host: Option<&str>, extra: &str) -> (u16, String, Vec<u8>) {
    let rest = url.strip_prefix("http://").unwrap();
    let (addr, path) = rest.split_at(rest.find('/').unwrap());
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {}\r\n{extra}Connection: close\r\n\r\n",
        host.unwrap_or(addr)
    )
    .unwrap();
    let mut reply = vec![];
    s.read_to_end(&mut reply).unwrap();
    let split = reply.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&reply[..split]).to_lowercase();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, head, reply[split + 4..].to_vec())
}

#[test]
fn not_set_up_errors_and_local_only_choices() {
    let d = launch(
        json!({"agent":{"local_only":true}}),
        "http://127.0.0.1:9/zim",
    );
    let status = d.get("/library");
    assert_eq!(
        (
            status["set_up"].clone(),
            status["download"]["state"].clone()
        ),
        (json!(false), json!("idle"))
    );
    for path in [
        "/library/search?q=x",
        "/library/page?path=x",
        "/library/article?path=x",
    ] {
        let (code, body) = request(&d, path);
        assert_eq!(
            (code, body["code"].as_str().unwrap()),
            (409, "not_configured"),
            "{path} {body}"
        );
    }
    assert_eq!(
        request(&d, "/library/search?q=%20").1,
        json!({"ok":true,"query":"","hits":[]})
    );
    assert_eq!(request(&d, "/library/page").1["error"], "path is required");
    let refused = d.post("/library/remove", json!({"book":BOOK}), 400);
    assert_eq!(
        (refused["code"].as_str(), refused["error"].as_str()),
        (Some("invalid"), Some("That archive is not in use."))
    );
    assert_eq!(
        d.post("/library/use", json!({"choice":"other:x"}), 400)["error"],
        "That choice is not offered any more."
    );
    assert_eq!(
        d.post("/library/use", json!({"books":[BOOK]}), 400)["error"],
        "Downloads are turned off by Local only."
    );
    let update = d.post("/library/update-now", json!({}), 400);
    assert!(
        update["error"]
            .as_str()
            .unwrap()
            .starts_with("Local only is on.")
    );
    let own = d.root.path().join("data/happy-bot/library");
    archive(&own, "2026-10", "");
    let choices = d.post("/library/choices", json!({"language":"DE"}), 200);
    assert_eq!(choices["language"], "de");
    assert!(
        choices["problem"]
            .as_str()
            .unwrap()
            .starts_with("Local only is on.")
    );
    assert_eq!(choices["offers"], json!([]));
    assert_eq!(choices["groups"][0]["id"], "reference");
    let found = &choices["found"][0];
    assert_eq!(
        found["id"],
        format!("folder:{}", own.canonicalize().unwrap().display())
    );
    assert_eq!(found["archives"][0]["title"], "ArchWiki");
    assert_eq!(found["in_use"], false);
    assert_eq!(
        d.post("/library/reload", json!({}), 200),
        json!({"ok":true})
    );
}

#[test]
fn download_read_update_schedule_and_remove() {
    let (kiwix, base) = Kiwix::start();
    let staging = tempfile::tempdir().unwrap();
    let (name, data) = archive(staging.path(), "2026-10", "");
    kiwix.publish(&name, &data, None);
    let d = launch(json!({}), &base);
    let choices = d.post("/library/choices", json!({"language":"en"}), 200);
    let arch = choices["offers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "archlinux")
        .unwrap();
    assert_eq!(arch["editions"][0]["book"], BOOK);
    assert_eq!(
        arch["editions"][0]["size"],
        data.len().div_ceil(1024) * 1024
    );
    let started = d.post(
        "/library/use",
        json!({"books":[BOOK],"auto_update":true}),
        200,
    );
    assert_eq!(started["started"], true, "{started}");
    let status = settled(&d);
    assert_eq!(status["download"]["state"], "done", "{status}");
    assert_eq!(status["download"]["message"], "ArchWiki is ready.");
    assert_eq!(
        (status["set_up"].clone(), status["auto_update"].clone()),
        (json!(true), json!(true))
    );
    assert_eq!(status["archives"][0]["updatable"], true);
    let own = d.root.path().join("data/happy-bot/library");
    assert_eq!(fs::read(own.join(&name)).unwrap(), data);
    let config: Value = serde_json::from_slice(
        &fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap(),
    )
    .unwrap();
    let reader = &config["tool_servers"]["library"];
    assert_eq!(
        reader["args"],
        json!(["--mode", "advanced", own.to_str().unwrap()])
    );
    assert_eq!(
        (reader["read_only"].clone(), reader["tools"].clone()),
        (json!(true), json!(["zim_query", "zim_search", "zim_get"]))
    );
    let units = d.root.path().join("config/systemd/user");
    let service = fs::read_to_string(units.join("happy-bot-library-update.service")).unwrap();
    assert!(service.contains("\"library\" \"update\"") && service.contains("X-HappyBot=yes"));
    let log = fs::read_to_string(d.root.path().join("systemctl.log")).unwrap();
    assert!(
        log.contains("--user enable --now happy-bot-library-update.timer"),
        "{log}"
    );

    let hits = request(&d, "/library/search?q=pacman").1;
    assert_eq!(
        hits["hits"],
        json!([{"title":"Pacman","location":"Pacman","snippet":"The package manager",
        "kind":"article","source":"library","archive":BOOK,"shelf":"ArchWiki"}]),
        "{hits}"
    );
    let named = request(&d, "/library/search?q=arch").1;
    assert_eq!(
        (
            named["hits"][0]["location"].as_str(),
            named["hits"][0]["snippet"].as_str()
        ),
        (Some("Pacman"), Some("The front page of this archive."))
    );
    let text = request(&d, "/library/article?path=Pacman").1;
    assert_eq!(
        (
            text["title"].as_str(),
            text["text"].as_str(),
            text["shelf"].as_str()
        ),
        (
            Some("Pacman"),
            Some("The **package** manager."),
            Some("ArchWiki")
        ),
        "{text}"
    );
    let old = request(&d, &format!("/library/article?archive={BOOK}&path=Old")).1;
    assert_eq!(
        (old["title"].as_str(), old["text"].as_str()),
        (Some("Old page"), Some("From the *reader*.")),
        "{old}"
    );
    assert_eq!(request(&d, "/library/article?path=Nope").0, 502);

    let address = request(&d, "/library/page?path=Pacman").1;
    let url = address["url"].as_str().unwrap();
    assert_eq!(
        (address["archive"].as_str(), address["shelf"].as_str()),
        (Some(BOOK), Some("ArchWiki"))
    );
    let (code, head, body) = page(url, None, "");
    assert_eq!(code, 200);
    assert!(
        head.contains("content-type: text/html; charset=utf-8")
            && head.contains("default-src 'self'")
    );
    assert!(String::from_utf8_lossy(&body).contains("<style id=\"happy-bot-fit\">"));
    let logo = url.replace("/Pacman", "/logo.png");
    let (code, head, body) = page(&logo, None, "Range: bytes=5-\r\n");
    assert_eq!((code, body.as_slice()), (206, &b"logo-bytes"[..]));
    assert!(head.contains("content-range: bytes 5-14/15"), "{head}");
    assert_eq!(page(&logo, Some("evil.example"), "").0, 404);
    assert_eq!(page(&url.replace("/Pacman", "/Missing"), None, "").0, 404);
    let token = url.split('/').nth(3).unwrap();
    assert_eq!(page(&url.replace(token, "guess"), None, "").0, 404);

    assert_eq!(
        d.post("/library/update-now", json!({}), 200),
        json!({"ok":true,"started":false,"available":[],"bytes":0})
    );
    let (newer, newer_data) = archive(staging.path(), "2026-11", " again");
    kiwix.publish(&newer, &newer_data, None);
    let check = d.post("/library/update-now", json!({"download":false}), 200);
    assert_eq!(
        check["available"],
        json!([{"book":BOOK,"title":"ArchWiki","file":newer,"bytes":newer_data.len()}])
    );
    assert_eq!(
        d.post("/library/update-now", json!({"download":true}), 200)["started"],
        true
    );
    let status = settled(&d);
    assert_eq!(
        status["download"]["message"], "Your offline library is up to date.",
        "{status}"
    );
    assert!(own.join(&newer).is_file() && !own.join(&name).exists());
    assert_eq!(
        request(&d, "/library/article?path=Pacman").1["text"],
        "The **package** manager again."
    );

    assert_eq!(
        d.post("/library/auto-update", json!({"enabled":false}), 200),
        json!({"ok":true})
    );
    assert!(!units.join("happy-bot-library-update.timer").exists());
    assert!(
        fs::read_to_string(d.root.path().join("systemctl.log"))
            .unwrap()
            .contains("disable --now")
    );
    let off = d.post("/library/remove", json!({"book":BOOK}), 200);
    assert!(
        off["message"]
            .as_str()
            .unwrap()
            .starts_with("The offline library is off. The archives are still in")
    );
    let after = d.get("/library");
    assert_eq!(
        (after["set_up"].clone(), after["books"].clone()),
        (json!(false), json!([]))
    );
    assert!(own.join(&newer).is_file(), "files stay");
}

#[test]
fn a_wrong_checksum_fails_and_keeps_nothing() {
    let (kiwix, base) = Kiwix::start();
    let staging = tempfile::tempdir().unwrap();
    let (name, data) = archive(staging.path(), "2026-10", "");
    kiwix.publish(&name, &data, Some(&"0".repeat(64)));
    let d = launch(json!({}), &base);
    d.post(
        "/library/use",
        json!({"books":[BOOK, "unix.stackexchange.com_en_all"]}),
        200,
    );
    let status = settled(&d);
    assert_eq!(status["download"]["state"], "failed", "{status}");
    let message = status["download"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("Not downloaded: ArchWiki: ")
            && message.contains("did not match Kiwix's checksum"),
        "{message}"
    );
    assert!(
        message.contains("Unix & Linux: Kiwix's list could not be read")
            || message.contains("Unix & Linux: Kiwix no longer"),
        "{message}"
    );
    let own = d.root.path().join("data/happy-bot/library");
    assert!(!own.join(&name).exists() && !own.join(format!("{name}.partial")).exists());
    assert_eq!(status["set_up"], false);
}

#[test]
fn the_monthly_job_runs_without_a_daemon() {
    let (kiwix, base) = Kiwix::start();
    let root = make_root();
    let p = root.path();
    fs::create_dir_all(p.join("home")).unwrap();
    tool(
        p,
        "notify-send",
        &format!("#!/bin/sh\necho \"$*\" >> {}/notify.log\n", p.display()),
    );
    let folder = p.join("archives");
    let (name, data) = archive(&folder, "2026-10", "");
    kiwix.publish(&name, &data, None);
    let (newer, newer_data) = archive(p, "2026-11", " again");
    kiwix.publish(&newer, &newer_data, None);
    let run = |download: bool| {
        let config = json!({"library":{"server":"","folders":[folder],"books":[BOOK],"auto_update":true,"download_monthly":download}});
        fs::write(p.join("config/happy-bot/config.json"), config.to_string()).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_happy-bot-daemon"))
            .env_clear()
            .env("PATH", p.join("bin"))
            .env("HOME", p.join("home"))
            .env("XDG_CONFIG_HOME", p.join("config"))
            .env("XDG_DATA_HOME", p.join("data"))
            .env("HAPPY_BOT_KIWIX_BASE", &base)
            .arg("library-update")
            .output()
            .unwrap();
        (
            out.status.success(),
            serde_json::from_slice::<Value>(&out.stdout).unwrap(),
        )
    };
    let (ok, result) = run(false);
    assert!(ok, "{result}");
    assert_eq!(result["action"], "available");
    let notified = fs::read_to_string(p.join("notify.log")).unwrap();
    assert!(
        notified.contains("Newer offline library editions are available ArchWiki ("),
        "{notified}"
    );
    let (ok, result) = run(true);
    assert!(ok, "{result}");
    assert_eq!(
        result,
        json!({"ok":true,"action":"downloaded","files":[newer]})
    );
    assert!(folder.join(&newer).is_file() && !folder.join(&name).exists());
    let (_, current) = run(true);
    assert_eq!(current["action"], "current");
}

/// A reader the KDE version launched through `uvx` moves onto the private
/// `openzim-mcp` at daemon start, keeping its folders and environment.
#[test]
fn uvx_reader_moves_to_the_private_program() {
    let root = make_root();
    let env = root
        .path()
        .join("data/happy-bot/features/environments/openzim-mcp==3.5.2");
    fs::create_dir_all(env.join("bin")).unwrap();
    for name in ["python", "openzim-mcp"] {
        let path = env.join("bin").join(name);
        fs::write(&path, "#!/bin/sh\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    fs::write(env.join(".ready"), b"").unwrap();
    let folder = root.path().join("data/happy-bot/library");
    fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_str().unwrap().to_owned();
    let config = json!({
        "library":{"folders":[folder],"server":"library"},
        "tool_servers":{"library":{"command":"uvx",
            "args":["--from","openzim-mcp==3.5.2","openzim-mcp","--mode","advanced",folder],
            "env":{"OPENZIM_MCP_RATE_LIMIT__BURST_SIZE":"600"},"read_only":true,
            "tools":["zim_query","zim_search","zim_get"]}},
    });
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let d = Daemon::start(root);
    let path = d.root.path().join("config/happy-bot/config.json");
    let deadline = Instant::now() + Duration::from_secs(5);
    let entry = loop {
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        if saved["tool_servers"]["library"]["command"] != "uvx" {
            break saved["tool_servers"]["library"].clone();
        }
        assert!(Instant::now() < deadline, "reader was not adopted");
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(
        entry["command"],
        env.join("bin/openzim-mcp").to_str().unwrap()
    );
    assert_eq!(entry["args"], json!(["--mode", "advanced", folder]));
    assert_eq!(entry["env"]["OPENZIM_MCP_RATE_LIMIT__BURST_SIZE"], "600");
    assert_eq!(
        entry["tools"],
        json!(["zim_query", "zim_search", "zim_get"])
    );
}
