//! Mock desktop session for the desktop contract tests: a private
//! `dbus-daemon` without service activation, mock KWin scripting and a mock
//! RemoteDesktop portal served with zbus, and fake desktop programs.
//!
//! The KWin mock cannot run JavaScript. It recognizes each snippet the daemon
//! sends, answers through the daemon's bridge object from a fixed window list
//! (`{w1}` Kate, `{t1}` Konsole), checks that every script file is private and
//! records what it was asked. The portal mock answers through Request objects
//! as the real portal does, can be told to decline, and records every key and
//! restore token. Fake `wl-paste`, `wl-copy`, `spectacle`, `pacman`,
//! `xdg-mime`, `kate` and `konsole` log to `<root>/log/<name>`. The bus and
//! the mock connections live as long as the returned `Desktop`.
use super::super::*;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value as Variant};

pub(super) const PNG_HEX: &str = "89504e470d0a1a0a0000000d4948445200000008000000040806000000b3cd7ef00000005049444154789c15ca211203311004b1c5c68b8d071f1eecb7f7af3a1561cd0c9ec11dbc8319fc063bf8066716cfe22edec52c7e8b5d7cfb0fc113dce00d26f8051b7cf987e2296ef11653fc8a2dbee20f0e344101d516bec60000000049454e44ae426082";

#[derive(Default)]
pub(super) struct Record {
    pub(super) scripts: Vec<String>,
    pub(super) active: String,
    pub(super) keys: Vec<(i32, u32)>,
    pub(super) decline: bool,
    pub(super) restore_tokens: Vec<String>,
}
pub(super) type Shared = Arc<Mutex<Record>>;

pub(super) fn window(id: &str, title: &str, app: &str) -> Value {
    json!({"id":id,"title":title,"app":app,"pid":0,"x":0,"y":0,"width":800,"height":600,
           "minimized":false,"fullscreen":false,"active":false,"screen":"DP-1","desktop":"1"})
}
pub(super) fn windows() -> Vec<Value> {
    vec![
        window("{w1}", "notes.txt — Kate", "org.kde.kate"),
        window("{t1}", "~ : bash — Konsole", "org.kde.konsole"),
    ]
}
/// The answer a real KWin would give to one of the daemon's snippets.
pub(super) fn answer(source: &str, record: &Shared) -> Value {
    let args: Value = source
        .split_once("var args = ")
        .and_then(|(_, rest)| rest.split_once(";\n"))
        .and_then(|(a, _)| serde_json::from_str(a).ok())
        .unwrap_or(Value::Null);
    let find = |q: &str| windows().into_iter().find(|w| w["id"] == q);
    if source.contains("var current = currentWindow();") {
        return windows()[0].clone();
    }
    if source.contains("workspace.activeWindow ? String") {
        return json!({"id": record.lock().unwrap().active});
    }
    if source.contains("isBrowser") {
        return json!(true);
    }
    if let Some(w) = args["window"].as_str() {
        let Some(found) = find(w) else {
            return json!({"matched":0});
        };
        if source.contains("workspace.activeWindow = w") {
            record.lock().unwrap().active = w.into();
        }
        return json!({"window":found});
    }
    Value::Null
}

pub(super) struct Scripting(Shared, u32);
#[zbus::interface(name = "org.kde.kwin.Scripting")]
impl Scripting {
    #[zbus(name = "loadScript")]
    async fn load_script(
        &mut self,
        path: String,
        _plugin: String,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> i32 {
        let source = fs::read_to_string(&path).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        self.0.lock().unwrap().scripts.push(source.clone());
        self.1 += 1;
        conn.object_server()
            .at(
                format!("/Scripting/Script{}", self.1),
                Script(self.0.clone(), source),
            )
            .await
            .unwrap();
        self.1 as i32
    }
    #[zbus(name = "unloadScript")]
    fn unload_script(&self, _plugin: String) -> bool {
        true
    }
}
pub(super) struct Script(Shared, String);
#[zbus::interface(name = "org.kde.kwin.Script")]
impl Script {
    #[zbus(name = "run")]
    async fn run(&self, #[zbus(connection)] conn: &zbus::Connection) {
        let call = self.1.split_once("callDBus(\"").unwrap().1;
        let parts: Vec<&str> = call.split("\", \"").collect();
        let (bus, token) = (
            parts[0].to_owned(),
            parts[4].split('"').next().unwrap().to_owned(),
        );
        let payload = json!({"ok":true,"value":answer(&self.1, &self.0)}).to_string();
        let conn = conn.clone();
        tokio::spawn(async move {
            let _ = conn
                .call_method(
                    Some(bus.as_str()),
                    "/io/github/dragonswithin/HappyBot/KWinBridge",
                    Some("io.github.dragonswithin.HappyBot.KWinBridge"),
                    "Result",
                    &(token, payload),
                )
                .await;
        });
    }
}

pub(super) struct Portal(Shared);
pub(super) fn owned(v: Variant<'_>) -> OwnedValue {
    v.try_into().unwrap()
}
impl Portal {
    fn respond(
        &self,
        conn: &zbus::Connection,
        header: &zbus::message::Header<'_>,
        options: &HashMap<String, OwnedValue>,
        code: u32,
        results: HashMap<String, OwnedValue>,
    ) -> OwnedObjectPath {
        let token = String::try_from(options["handle_token"].try_clone().unwrap()).unwrap();
        let sender = header
            .sender()
            .unwrap()
            .trim_start_matches(':')
            .replace('.', "_");
        let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
        let conn = conn.clone();
        let signal_path = path.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            conn.emit_signal(
                None::<()>,
                signal_path.as_str(),
                "org.freedesktop.portal.Request",
                "Response",
                &(code, results),
            )
            .await
            .unwrap();
        });
        OwnedObjectPath::try_from(path).unwrap()
    }
}
#[zbus::interface(name = "org.freedesktop.portal.RemoteDesktop")]
impl Portal {
    async fn create_session(
        &self,
        options: HashMap<String, OwnedValue>,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> OwnedObjectPath {
        let results = HashMap::from([(
            "session_handle".to_owned(),
            owned(Variant::from(
                "/org/freedesktop/portal/desktop/session/1/happy",
            )),
        )]);
        self.respond(conn, &header, &options, 0, results)
    }
    async fn select_devices(
        &self,
        _session: OwnedObjectPath,
        options: HashMap<String, OwnedValue>,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> OwnedObjectPath {
        if let Some(t) = options.get("restore_token") {
            let t = String::try_from(t.try_clone().unwrap()).unwrap();
            self.0.lock().unwrap().restore_tokens.push(t);
        }
        self.respond(conn, &header, &options, 0, HashMap::new())
    }
    async fn start(
        &self,
        _session: OwnedObjectPath,
        _parent: String,
        options: HashMap<String, OwnedValue>,
        #[zbus(connection)] conn: &zbus::Connection,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) -> OwnedObjectPath {
        if self.0.lock().unwrap().decline {
            return self.respond(conn, &header, &options, 1, HashMap::new());
        }
        let results = HashMap::from([
            ("devices".to_owned(), owned(Variant::from(1u32))),
            (
                "restore_token".to_owned(),
                owned(Variant::from("granted-token")),
            ),
        ]);
        self.respond(conn, &header, &options, 0, results)
    }
    fn notify_keyboard_keysym(
        &self,
        _session: OwnedObjectPath,
        _options: HashMap<String, OwnedValue>,
        keysym: i32,
        state: u32,
    ) {
        self.0.lock().unwrap().keys.push((keysym, state));
    }
}

/// A private bus with mock KWin and portal services, alive while held.
pub(super) struct Desktop {
    bus: Child,
    _runtime: tokio::runtime::Runtime,
    pub(super) record: Shared,
}
impl Drop for Desktop {
    fn drop(&mut self) {
        let _ = self.bus.kill();
        let _ = self.bus.wait();
    }
}
pub(super) fn desktop(root: &Path) -> Desktop {
    let socket = root.join("fixture-bus");
    let config = root.join("bus.conf");
    fs::write(&config, format!(
        r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path={}</listen>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#,
        socket.display()
    )).unwrap();
    let bus = Command::new("dbus-daemon")
        .arg(format!("--config-file={}", config.display()))
        .arg("--nofork")
        .stdout(Stdio::null())
        .spawn()
        .expect("dbus-daemon is required for desktop contract tests");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket.exists() {
        assert!(Instant::now() < deadline, "private bus did not start");
        thread::sleep(Duration::from_millis(10));
    }
    let record: Shared = Arc::default();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let address = format!("unix:path={}", socket.display());
    let shared = record.clone();
    runtime.block_on(async move {
        for (name, kwin) in [
            ("org.kde.KWin", true),
            ("org.freedesktop.portal.Desktop", false),
        ] {
            let builder = zbus::connection::Builder::address(address.as_str())
                .unwrap()
                .name(name)
                .unwrap();
            let builder = if kwin {
                builder
                    .serve_at("/Scripting", Scripting(shared.clone(), 0))
                    .unwrap()
            } else {
                builder
                    .serve_at("/org/freedesktop/portal/desktop", Portal(shared.clone()))
                    .unwrap()
            };
            // Keep the connection alive for the runtime's lifetime.
            std::mem::forget(builder.build().await.unwrap());
        }
    });
    Desktop {
        bus,
        _runtime: runtime,
        record,
    }
}
pub(super) fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}
/// Fake desktop programs that log to `<root>/log/<name>`.
pub(super) fn programs(root: &Path) {
    let log = root.join("log");
    fs::create_dir_all(&log).unwrap();
    let log = log.display();
    fs::write(
        root.join("shot.png"),
        PNG_HEX
            .as_bytes()
            .chunks(2)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
            .collect::<Vec<_>>(),
    )
    .unwrap();
    let shot = root.join("shot.png");
    script(
        root,
        "wl-paste",
        &format!(
            r#"echo "$*" >> {log}/wl-paste
case "$*" in *--primary*) /usr/bin/printf 'teh selected text' ;; *) /usr/bin/cat {log}/clipboard 2>/dev/null || /usr/bin/printf 'old clip' ;; esac"#
        ),
    );
    script(
        root,
        "wl-copy",
        &format!(
            r#"/usr/bin/cat > {log}/clipboard; /usr/bin/cat {log}/clipboard >> {log}/wl-copy; echo >> {log}/wl-copy"#
        ),
    );
    script(
        root,
        "spectacle",
        &format!(
            r#"echo "$*" >> {log}/spectacle
for last; do :; done
/usr/bin/cp {} "$last""#,
            shot.display()
        ),
    );
    script(
        root,
        "pacman",
        r#"case "$1" in -Qqo) echo testpkg ;; *) exit 1 ;; esac"#,
    );
    script(root, "xdg-mime", "echo firefox.desktop");
    for name in ["kate", "konsole"] {
        script(
            root,
            name,
            &format!(r#"for a; do /usr/bin/printf "%s\\n" "$a"; done >> {log}/{name}"#),
        );
    }
    let apps = root.join("data/applications");
    fs::create_dir_all(&apps).unwrap();
    fs::write(
        apps.join("org.kde.kate.desktop"),
        "[Desktop Entry]\nName=Kate\nIcon=kate\n[Desktop Action new]\nName=New\n",
    )
    .unwrap();
}
pub(super) fn read_log(root: &Path, name: &str) -> String {
    fs::read_to_string(root.join("log").join(name)).unwrap_or_default()
}
pub(super) fn start(root: TempDir, config: Value, wayland: bool) -> Daemon {
    fs::write(
        root.path().join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let mut cmd = command(root.path(), "0");
    if wayland {
        cmd.env("WAYLAND_DISPLAY", "wayland-test");
    }
    Daemon::start_command(root, cmd)
}
pub(super) fn change_settings(d: &Daemon, edit: impl FnOnce(&mut Value)) {
    let mut settings = d.get("/settings")["settings"].clone();
    edit(&mut settings);
    d.raw_put_settings(settings);
}
impl Daemon {
    pub(super) fn raw_put_settings(&self, settings: Value) {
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
        assert_eq!(
            status,
            200,
            "{}",
            reply.body_mut().read_to_string().unwrap()
        );
    }
}
