//! Device and desktop settings tools driven through real assistant turns.
//!
//! A scripted model fixture asks the daemon to call one tool per turn. The
//! utilities are `fake_devices.py`, linked into the temporary `bin` folder
//! under each program's name, so every change is checked against the state
//! the fake records rather than its exit code. A private `dbus-daemon`
//! serves mock MPRIS, Klipper and KWin input-device objects for the bus
//! tools; that case is skipped when `dbus-daemon` is not installed. No test
//! touches the real desktop, session bus or clipboard.
use super::*;
use std::{
    io::{BufRead, BufReader},
    net::TcpListener,
    os::unix::fs::symlink,
};

const PROGRAMS: &[&str] = &[
    "wpctl",
    "pactl",
    "nmcli",
    "bluetoothctl",
    "kscreen-doctor",
    "kreadconfig6",
    "kwriteconfig6",
    "plasma-apply-cursortheme",
    "plasma-apply-colorscheme",
    "lpstat",
    "lpoptions",
    "cancel",
    "lsblk",
    "udisksctl",
    "yt-dlp",
    "wl-copy",
    "wl-paste",
    "qdbus6",
    "xdg-open",
    "kcmshell6",
];

fn state() -> Value {
    let stream = |index: u32, name: &str| {
        json!({"index":index,"mute":false,"volume":{"front-left":{"value_percent":"100%"}},
            "properties":{"application.name":name,"application.process.binary":name.to_lowercase()}})
    };
    json!({
        "mic_muted": false,
        "pactl": {
            "sinks": [{"name":"alsa.speakers","description":"Speakers","mute":false,"volume":{"front-left":{"value_percent":"50%"}}},
                      {"name":"bluez.headphones","description":"Headphones","mute":false,"volume":{"front-left":{"value_percent":"30%"}}}],
            "sources": [{"name":"alsa.speakers.monitor","description":"Monitor"},
                        {"name":"alsa.mic","description":"Microphone","mute":false,"volume":{"front-left":{"value_percent":"80%"}}}],
            "sink-inputs": [stream(7, "Firefox"), stream(9, "VLC")],
            "default_sink": "alsa.speakers",
            "default_source": "alsa.mic"
        },
        "wifi": ["Home", "Cafe:Free", "Ghost"],
        "wifi_ok": ["Home", "Cafe:Free"],
        "wifi_active": "Cafe:Free",
        "vpn": {"Work": false, "Lab": false},
        "bluetooth": {"AA:BB:CC:DD:EE:01": {"name":"Ear Buds","connected":false},
                      "AA:BB:CC:DD:EE:02": {"name":"Mouse","connected":true}},
        "outputs": [
            {"name":"eDP-1","connected":true,"enabled":true,"priority":1,"scale":1.25,"rotation":1,
             "size":{"width":2560,"height":1600},"currentModeId":"2",
             "modes":[{"id":"1","refreshRate":59.94,"size":{"width":2560,"height":1600}},
                      {"id":"2","refreshRate":143.98,"size":{"width":2560,"height":1600}}]},
            {"name":"HDMI-A-1","connected":true,"enabled":true,"priority":2,"scale":1,"rotation":1,
             "size":{"width":1920,"height":1080},"currentModeId":"5",
             "modes":[{"id":"5","refreshRate":60.0,"size":{"width":1920,"height":1080}}]}],
        "kde": {"kwinrc|Windows|BorderlessMaximizedWindows": "false"},
        "cursor": "breeze_cursors",
        "cursors": [["Breeze", "breeze_cursors"], ["Adwaita", "Adwaita"]],
        "printers": ["Office", "Laser"],
        "default_printer": "Office",
        "jobs": [["Office-12", "test-user"], ["Laser-3", "test-user"]],
        "lsblk": {"blockdevices": [
            {"name":"sda","path":"/dev/sda","tran":"sata","rm":false,"hotplug":true,"size":"1T","type":"disk","mountpoints":[null],
             "children":[{"name":"sda1","path":"/dev/sda1","fstype":"ext4","size":"1T","type":"part","mountpoints":["/"]}]},
            {"name":"sdb","path":"/dev/sdb","tran":"usb","rm":true,"size":"16G","type":"disk","mountpoints":[null],
             "children":[{"name":"sdb1","path":"/dev/sdb1","label":"STICK","fstype":"vfat","size":"16G","type":"part","mountpoints":[null]}]}]},
        "clipboard": "old text"
    })
}
struct Bench {
    d: Daemon,
    server: TcpListener,
    _bus: Option<Bus>,
}
/// A private `dbus-daemon` without service activation, stopped on drop.
struct Bus(std::process::Child);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn private_bus(base: &Path) -> Option<Bus> {
    let socket = base.join("fixture-bus");
    let config = base.join("bus.conf");
    fs::write(
        &config,
        format!(
            r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth>
<policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#,
            socket.display()
        ),
    )
    .unwrap();
    let child = Command::new("dbus-daemon")
        .arg(format!("--config-file={}", config.display()))
        .arg("--nofork")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let bus = Bus(child);
    let start = Instant::now();
    while !socket.exists() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "private bus did not start"
        );
        thread::sleep(Duration::from_millis(10));
    }
    Some(bus)
}
fn bench(extra: Value, env: &[(&str, &str)]) -> Bench {
    bench_on(extra, env, false).unwrap()
}
fn bench_on(extra: Value, env: &[(&str, &str)], with_bus: bool) -> Option<Bench> {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let root = make_root();
    let base = root.path();
    let fake = base.join("fake_devices.py");
    fs::write(&fake, include_str!("fake_devices.py")).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    for name in PROGRAMS {
        symlink(&fake, base.join("bin").join(name)).unwrap();
    }
    fs::write(base.join("state.json"), state().to_string()).unwrap();
    for dir in ["music/Band", "downloads"] {
        fs::create_dir_all(base.join(dir)).unwrap();
    }
    fs::write(base.join("music/Band/One.mp3"), b"").unwrap();
    let schemas = base.join("share/config.kcfg");
    fs::create_dir_all(&schemas).unwrap();
    fs::write(
        schemas.join("kwin.kcfg"),
        r#"<?xml version="1.0"?><kcfg xmlns="http://www.kde.org/standards/kcfg/1.0"><kcfgfile arg="true"/>
<group name="Windows"><entry name="BorderlessMaximizedWindows" type="Bool"><label>Hide borders</label><default>false</default></entry></group></kcfg>"#,
    )
    .unwrap();
    fs::write(base.join("music/Band/Two.flac"), b"").unwrap();
    fs::write(
        base.join("config/user-dirs.dirs"),
        format!(
            "XDG_MUSIC_DIR=\"{}/music\"\nXDG_DOWNLOAD_DIR=\"{}/downloads\"\n",
            base.display(),
            base.display()
        ),
    )
    .unwrap();
    let mut config = json!({"models":{"bot":{"model":"small","provider":"openai_compatible",
        "base_url":format!("http://{}/v1",server.local_addr().unwrap()),"api_key":"Secret-Model-Key",
        "context_window":16384}},"model_order":["bot"],"approval_policy":"changes"});
    for (k, v) in extra.as_object().unwrap() {
        config[k] = v.clone();
    }
    fs::write(
        base.join("config/happy-bot/config.json"),
        config.to_string(),
    )
    .unwrap();
    let bus = if with_bus {
        Some(private_bus(base)?)
    } else {
        None
    };
    let mut cmd = command(base, "0");
    cmd.env("XDG_DATA_DIRS", base.join("share"));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let d = Daemon::start_command(root, cmd);
    Some(Bench {
        d,
        server,
        _bus: bus,
    })
}
fn model_request(listener: &TcpListener) -> (TcpStream, Value) {
    listener.set_nonblocking(true).unwrap();
    let start = Instant::now();
    let mut stream = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(start.elapsed() < Duration::from_secs(8), "no model request");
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
/// The outcome of one tool call in its own turn.
struct Call {
    approval: Option<Value>,
    result: Value,
    offered: Vec<String>,
}
impl Bench {
    fn path(&self, rel: &str) -> std::path::PathBuf {
        self.d.root.path().join(rel)
    }
    fn state(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path("state.json")).unwrap()).unwrap()
    }
    fn calls(&self) -> String {
        fs::read_to_string(self.path("calls.log")).unwrap_or_default()
    }
    /// Ask once, let the model call `name`, answer an approval with
    /// `decision`, and finish the turn.
    fn call(&self, name: &str, args: Value, decision: &str) -> Call {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        let res = agent
            .post(format!("http://{}/ask", self.d.addr()))
            .header("Authorization", format!("Bearer {}", self.d.token))
            .header("Content-Type", "application/json")
            .send(json!({"message":format!("please use {name}")}).to_string())
            .unwrap();
        let mut events = BufReader::new(res.into_body().into_reader())
            .lines()
            .filter_map(|row| {
                Some(serde_json::from_str::<Value>(row.unwrap().strip_prefix("data: ")?).unwrap())
            });
        let (mut s, body) = model_request(&self.server);
        let offered = body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                t["function"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        let row = json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_one",
            "function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]});
        write!(s, "data: {row}\n\ndata: [DONE]\n\n").unwrap();
        drop(s);
        let mut approval = None;
        let result = loop {
            let e = events.next().expect("turn ended before the tool result");
            if e["type"] == "approval_required" {
                self.d
                    .post("/approve", json!({"id":e["id"],"decision":decision}), 200);
                approval = Some(e);
            } else if e["type"] == "tool_result" {
                break e;
            }
        };
        if decision != "deny" || approval.is_none() {
            let (mut s, _) = model_request(&self.server);
            let row = json!({"choices":[{"delta":{"content":"Done"},"finish_reason":"stop"}]});
            write!(s, "data: {row}\n\ndata: [DONE]\n\n").unwrap();
        }
        for _ in events {}
        Call {
            approval,
            result,
            offered,
        }
    }
    /// A successful call's text, after checking its approval risk.
    fn ok(&self, name: &str, args: Value, risk: Option<&str>) -> String {
        let c = self.call(name, args, "allow");
        assert_eq!(
            c.approval.as_ref().map(|a| a["risk"].as_str().unwrap()),
            risk,
            "{name}"
        );
        assert_eq!(c.result["ok"], true, "{name}: {}", c.result);
        c.result["text"].as_str().unwrap().to_owned()
    }
    fn fails(&self, name: &str, args: Value) -> String {
        let c = self.call(name, args, "allow");
        assert_eq!(c.result["ok"], false, "{name}: {}", c.result);
        c.result["text"].as_str().unwrap().to_owned()
    }
}

#[test]
fn sound_network_bluetooth_and_printers_read_back() {
    let b = bench(json!({}), &[]);
    let listing = b.ok("list_audio_devices", json!({}), None);
    assert!(
        listing.contains(" * Speakers  [alsa.speakers]  50%"),
        "{listing}"
    );
    assert!(!listing.contains("Monitor"));
    assert!(listing.contains("  Firefox  (stream 7)  100%"));
    let c = b.call(
        "set_default_audio_device",
        json!({"kind":"output","device":"head"}),
        "deny",
    );
    assert_eq!(c.approval.unwrap()["risk"], "change");
    assert_eq!(c.result["ok"], false);
    assert!(!b.calls().contains("set-default-sink"));
    assert_eq!(
        b.ok(
            "set_default_audio_device",
            json!({"kind":"output","device":"head"}),
            Some("change")
        ),
        "The default output is now Headphones."
    );
    assert_eq!(b.state()["pactl"]["default_sink"], "bluez.headphones");
    assert!(
        b.fails(
            "set_default_audio_device",
            json!({"kind":"input","device":"zzz"})
        )
        .starts_with("No device matches 'zzz'.")
    );
    assert_eq!(
        b.ok(
            "set_app_volume",
            json!({"application":"fire","percent":40,"mute":true}),
            Some("change")
        ),
        "Set Firefox to 40%, muted."
    );
    let streams = b.state()["pactl"]["sink-inputs"].clone();
    assert_eq!(streams[0]["volume"]["front-left"]["value_percent"], "40%");
    assert_eq!(streams[1]["mute"], false);
    assert_eq!(
        b.ok(
            "set_microphone_mute",
            json!({"mute":"toggle"}),
            Some("change")
        ),
        "The microphone is now muted."
    );

    let networks = b.ok("list_wifi_networks", json!({}), None);
    assert_eq!(
        networks,
        "  Home  signal 70%  WPA2\n* Cafe:Free  signal 70%  WPA2\n  Ghost  signal 70%  WPA2"
    );
    let joined = b.ok(
        "connect_wifi",
        json!({"ssid":"Home","password":"pw-123"}),
        Some("change"),
    );
    assert_eq!(
        joined,
        "Device 'wlan0' successfully activated with 'id-Home'."
    );
    assert!(!joined.contains("pw-123"));
    assert!(
        b.calls()
            .contains(r#"["nmcli", "device", "wifi", "connect", "Home", "password", "pw-123"]"#)
    );
    assert!(
        b.fails("connect_wifi", json!({"ssid":"Ghost"}))
            .contains("Ghost is not the active Wi-Fi network")
    );
    assert_eq!(
        b.ok("vpn_connections", json!({}), None),
        "Lab (vpn)\nWork (vpn)"
    );
    assert!(
        b.fails("set_vpn", json!({"connect":true}))
            .starts_with("Say which VPN.")
    );
    assert_eq!(
        b.ok(
            "set_vpn",
            json!({"name":"wor","connect":true}),
            Some("change")
        ),
        "Connected to Work."
    );
    assert_eq!(b.state()["vpn"]["Work"], true);

    assert_eq!(
        b.ok("bluetooth_devices", json!({}), None),
        "Ear Buds: paired, disconnected, battery 80%\nMouse: paired, connected, battery 80%"
    );
    assert_eq!(
        b.ok(
            "bluetooth_action",
            json!({"action":"connect","device":"buds"}),
            Some("change")
        ),
        "Connected Ear Buds."
    );
    assert_eq!(
        b.state()["bluetooth"]["AA:BB:CC:DD:EE:01"]["connected"],
        true
    );

    let printers = b.ok("printers", json!({}), None);
    assert!(printers.ends_with(
        "Print jobs waiting:\nJob ID: Office-12 | Owner: test-user | Size: 2048 bytes  Mon 01 Jan\nJob ID: Laser-3 | Owner: test-user | Size: 2048 bytes  Mon 01 Jan"
    ));
    assert_eq!(
        b.ok(
            "printer_action",
            json!({"action":"set_default","printer":"Laser"}),
            Some("change")
        ),
        "Laser is now your default printer."
    );
    assert!(
        b.fails(
            "printer_action",
            json!({"action":"set_default","printer":"Nope"})
        )
        .len()
            > 1
    );
    assert_eq!(
        b.ok(
            "printer_action",
            json!({"action":"cancel_job","job":"Office-12"}),
            Some("change")
        ),
        "Cancelled print job Office-12."
    );
    assert_eq!(b.state()["jobs"], json!([["Laser-3", "test-user"]]));
}

#[test]
fn displays_settings_themes_and_undo() {
    let b = bench(json!({}), &[]);
    assert_eq!(
        b.ok("list_displays", json!({}), None),
        "eDP-1: on, 2560x1600, 144 Hz, scale 1.25, primary\nHDMI-A-1: on, 1920x1080, 60 Hz, scale 1"
    );
    assert!(
        b.fails(
            "configure_displays",
            json!({"disable":["eDP-1","HDMI-A-1"]})
        )
        .contains("at least one must stay on")
    );
    assert!(!b.calls().contains("disable"));
    assert_eq!(
        b.ok(
            "configure_displays",
            json!({"disable":["HDMI-A-1"]}),
            Some("change")
        ),
        "Displays now: eDP-1 on, HDMI-A-1 off"
    );
    assert_eq!(
        b.ok(
            "set_display_mode",
            json!({"display":"eDP-1","scale":1.5,"refresh_rate":60}),
            Some("change")
        ),
        "Display eDP-1 is now 2560x1600@60, scale 1.5, rotation normal (was 2560x1600@144, scale 1.25, normal)."
    );
    let undone = b.ok("undo_change", json!({}), Some("change"));
    assert!(
        undone.starts_with("Display eDP-1 is now 2560x1600@144, scale 1.25"),
        "{undone}"
    );
    assert_eq!(b.state()["outputs"][0]["scale"], 1.25);

    let found = b.ok(
        "find_desktop_setting",
        json!({"words":"borderless windows"}),
        None,
    );
    assert!(
        found.contains("- kwinrc [Windows] BorderlessMaximizedWindows: Bool, default false. Hide borders. Now: false"),
        "{found}"
    );
    assert!(
        b.fails(
            "change_desktop_setting",
            json!({"file":"kwinrc","group":"Windows","key":"Invented","value":true})
        )
        .contains("is not a setting KDE describes")
    );
    assert_eq!(
        b.fails(
            "change_desktop_setting",
            json!({"file":"kwinrc","group":"Windows","key":"BorderlessMaximizedWindows","value":"maybe"})
        ),
        "BorderlessMaximizedWindows is true or false."
    );
    assert_eq!(
        b.ok(
            "change_desktop_setting",
            json!({"file":"kwinrc","group":"Windows","key":"BorderlessMaximizedWindows","value":true}),
            Some("change")
        ),
        "Set kwinrc [Windows] BorderlessMaximizedWindows = true (was false). It applies at once."
    );
    assert!(b.calls().contains(r#""--notify", "--file", "kwinrc", "--group", "Windows", "--key", "BorderlessMaximizedWindows", "--type", "bool", "true"]"#));
    assert_eq!(
        b.ok(
            "write_kde_setting",
            json!({"file":"dolphinrc","group":"General","key":"ShowFullPath","value":true}),
            Some("change")
        ),
        "Set [General] ShowFullPath = true in dolphinrc. Some applications apply it only after a restart."
    );
    assert_eq!(
        b.ok("undo_change", json!({}), Some("change")),
        "Removed [General] ShowFullPath from dolphinrc again."
    );
    assert!(
        b.state()["kde"]
            .get("dolphinrc|General|ShowFullPath")
            .is_none()
    );
    let c = b.call(
        "write_kde_setting",
        json!({"file":"/etc/xdg/kdeglobals","group":"KDE","key":"x","value":1}),
        "allow",
    );
    assert_eq!(c.approval.unwrap()["risk"], "danger");
    assert!(
        c.result["text"]
            .as_str()
            .unwrap()
            .contains("is not a settings file in")
    );
    for bad in ["../.bashrc", "happy-bot/config.json"] {
        assert!(
            b.fails(
                "write_kde_setting",
                json!({"file":bad,"group":"g","key":"k","value":"v"})
            )
            .len()
                > 1
        );
    }
    assert!(!b.calls().contains("bashrc\", \"--group"));

    let themes = b.ok("list_themes", json!({"kind":"cursor"}), None);
    assert_eq!(themes, "Cursor themes: Breeze (current), Adwaita");
    assert_eq!(
        b.ok(
            "set_theme",
            json!({"kind":"cursor","name":"adwaita"}),
            Some("change")
        ),
        "The cursor theme is now Adwaita."
    );
    assert_eq!(
        b.ok("undo_change", json!({}), Some("change")),
        "The cursor theme is breeze_cursors again."
    );
    assert_eq!(
        b.ok(
            "set_accent_color",
            json!({"color":"#3daee9"}),
            Some("change")
        ),
        "Accent colour set to #3daee9."
    );
    assert_eq!(
        b.state()["kde"]["kdeglobals|General|AccentColor"],
        "61,174,233"
    );
    assert!(
        b.fails("set_accent_color", json!({"color":"#zz"}))
            .contains("'color' must be")
    );
    // The file is written and read back; KWin is not running to reload it.
    assert_eq!(
        b.fails("set_key_repeat", json!({"delay_ms":299.5})),
        "The desktop service did not accept this request."
    );
    assert_eq!(b.state()["kde"]["kcminputrc|Keyboard|RepeatDelay"], "300");

    let c = b.call(
        "dbus_call",
        json!({"service":"org.kde.KWin","path":"/KWin","method":"org.kde.KWin.showDesktop"}),
        "allow",
    );
    assert_eq!(c.approval.unwrap()["risk"], "change");
    assert_eq!(
        c.result["text"],
        "called org.kde.KWin /KWin org.kde.KWin.showDesktop"
    );
    let c = b.call(
        "dbus_call",
        json!({"bus":"system","service":"org.freedesktop.login1","path":"/org/freedesktop/login1",
            "method":"org.freedesktop.login1.Manager.PowerOff","arguments":[false]}),
        "deny",
    );
    assert_eq!(c.approval.unwrap()["risk"], "danger");
    assert!(!b.calls().contains("PowerOff"));
}

#[test]
fn clipboard_media_drives_and_unavailable_services() {
    let b = bench(json!({}), &[("WAYLAND_DISPLAY", "wayland-test")]);
    assert_eq!(b.ok("clipboard_text", json!({}), None), "old text");
    assert_eq!(
        b.ok("set_clipboard", json!({"text":"new words"}), Some("change")),
        "Clipboard set (9 characters)."
    );
    assert_eq!(b.state()["clipboard"], "new words");
    assert_eq!(
        b.ok("undo_change", json!({}), Some("change")),
        "Put the previous clipboard contents back."
    );
    assert_eq!(b.state()["clipboard"], "old text");
    assert_eq!(
        b.fails("clipboard_history", json!({})),
        "The clipboard history is not available."
    );

    let saved = b.ok(
        "make_playlist",
        json!({"name":"Road: Trip","include":["band one","two"]}),
        Some("change"),
    );
    let list = b.path("music/Playlists/Road Trip.m3u");
    assert_eq!(
        saved,
        format!("Saved the playlist {} with 2 tracks.", list.display())
    );
    assert_eq!(
        fs::read_to_string(&list).unwrap(),
        format!(
            "#EXTM3U\n{0}/music/Band/One.mp3\n{0}/music/Band/Two.flac\n",
            b.d.root.path().display()
        )
    );
    assert!(
        b.fails(
            "make_playlist",
            json!({"name":"Road Trip","include":["band"]})
        )
        .ends_with("already exists. Choose another playlist name.")
    );
    let c = b.call("undo_change", json!({}), "allow");
    assert_eq!(c.approval.unwrap()["risk"], "danger");
    assert!(!list.exists());
    assert!(
        b.ok("play_music", json!({"query":"band"}), Some("change"))
            .starts_with("Playing 2 track(s) matching 'band', starting with One.mp3.")
    );
    assert!(b.calls().contains("[\"xdg-open\""));
    let got = b.ok(
        "download_media",
        json!({"url":"https://media.example/clip","audio_only":true}),
        Some("change"),
    );
    let clip = b.path("downloads/Clip.mp3");
    assert_eq!(got, format!("Saved {}.", clip.display()));
    assert!(
        b.calls().contains(
            "\"-x\", \"--audio-format\", \"mp3\", \"--\", \"https://media.example/clip\""
        )
    );
    assert!(
        b.fails("download_media", json!({"url":"file:///etc/passwd"}))
            .contains("http(s)")
    );

    let drives = b.ok("list_drives", json!({}), None);
    assert!(drives.contains("/dev/sdb1  STICK  16G  removable  transport: usb  not mounted"));
    assert!(
        b.fails(
            "drive_action",
            json!({"action":"eject","drive":"/dev/sda1"})
        )
        .contains("internal drive")
    );
    assert!(
        b.ok(
            "drive_action",
            json!({"action":"mount","drive":"STICK"}),
            Some("change")
        )
        .starts_with("Mounted /dev/sdb1 at /run/media/user/STICK")
    );
    assert_eq!(
        b.ok(
            "drive_action",
            json!({"action":"eject","drive":"STICK"}),
            Some("change")
        ),
        "STICK can be unplugged now."
    );
    assert!(
        b.calls()
            .contains(r#"["udisksctl", "power-off", "-b", "/dev/sdb"]"#)
    );

    // No session bus here: bus tools fail alone and the rest keep working.
    assert_eq!(
        b.fails("input_devices", json!({})),
        "Input devices are not available here."
    );
    assert!(b.fails("now_playing", json!({})).len() > 1);
    fs::remove_file(b.path("bin/lsblk")).unwrap();
    assert_eq!(
        b.fails("list_drives", json!({})),
        "Install lsblk to use this feature."
    );
    assert!(
        b.ok("vpn_connections", json!({}), None)
            .contains("Work (vpn)")
    );
}

#[test]
fn switched_off_group_is_not_offered() {
    let b = bench(json!({"agent":{"disabled_tool_groups":["system"]}}), &[]);
    let c = b.call(
        "set_theme",
        json!({"kind":"cursor","name":"Adwaita"}),
        "allow",
    );
    assert!(
        !c.offered
            .iter()
            .any(|n| n == "set_theme" || n == "list_drives")
    );
    assert!(c.offered.iter().any(|n| n == "clipboard_text"));
    assert_eq!(c.result["ok"], false);
    assert!(c.approval.is_none());
    assert_eq!(b.state()["cursor"], "breeze_cursors");
}

mod mock {
    //! Session-bus stand-ins for an MPRIS player, Klipper and KWin's input devices.
    use serde_json::{Value, json};
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };
    use zbus::zvariant::{OwnedValue, Value as V};

    pub type Shared = Arc<Mutex<Value>>;
    fn owned(v: V<'_>) -> OwnedValue {
        v.try_into().unwrap()
    }
    pub struct Player(pub Shared);
    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Player {
        fn seek(&self, offset: i64) {
            let mut s = self.0.lock().unwrap();
            s["position"] = (s["position"].as_i64().unwrap() + offset).into();
        }
        #[zbus(property)]
        fn playback_status(&self) -> String {
            "Playing".into()
        }
        #[zbus(property)]
        fn position(&self) -> i64 {
            self.0.lock().unwrap()["position"].as_i64().unwrap()
        }
        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedValue> {
            HashMap::from([
                ("xesam:title".into(), owned(V::from("Song"))),
                ("xesam:artist".into(), owned(V::from(vec!["A".to_owned()]))),
                ("xesam:album".into(), owned(V::from("LP"))),
                ("mpris:length".into(), owned(V::from(180_000_000i64))),
            ])
        }
    }
    pub struct Klipper(pub Shared);
    #[zbus::interface(name = "org.kde.klipper.klipper")]
    impl Klipper {
        #[zbus(name = "getClipboardContents")]
        fn get(&self) -> String {
            self.0.lock().unwrap()["clip"][0].as_str().unwrap().into()
        }
        #[zbus(name = "setClipboardContents")]
        fn set(&self, text: String) {
            let mut s = self.0.lock().unwrap();
            s["clip"].as_array_mut().unwrap().insert(0, text.into());
        }
        #[zbus(name = "getClipboardHistoryItem")]
        fn item(&self, index: i32) -> String {
            self.0.lock().unwrap()["clip"][index as usize]
                .as_str()
                .unwrap_or_default()
                .into()
        }
    }
    pub struct Manager;
    #[zbus::interface(name = "org.kde.KWin.InputDeviceManager")]
    impl Manager {
        #[zbus(property, name = "devicesSysNames")]
        fn names(&self) -> Vec<String> {
            vec!["event5".into(), "event9".into()]
        }
    }
    pub struct Touchpad(pub Shared);
    #[zbus::interface(name = "org.kde.KWin.InputDevice")]
    impl Touchpad {
        #[zbus(property, name = "name")]
        fn name(&self) -> String {
            "Touch Pad".into()
        }
        #[zbus(property, name = "touchpad")]
        fn touchpad(&self) -> bool {
            true
        }
        #[zbus(property, name = "pointer")]
        fn pointer(&self) -> bool {
            true
        }
        #[zbus(property, name = "tapToClick")]
        fn tap(&self) -> bool {
            self.0.lock().unwrap()["tap"] == true
        }
        #[zbus(property, name = "tapToClick")]
        fn set_tap(&self, on: bool) {
            self.0.lock().unwrap()["tap"] = on.into()
        }
        #[zbus(property, name = "naturalScroll")]
        fn natural(&self) -> bool {
            false
        }
        #[zbus(property, name = "pointerAcceleration")]
        fn speed(&self) -> f64 {
            self.0.lock().unwrap()["speed"].as_f64().unwrap()
        }
        #[zbus(property, name = "pointerAcceleration")]
        fn set_speed(&self, v: f64) {
            self.0.lock().unwrap()["speed"] = v.into()
        }
    }
    pub struct Keyboard;
    #[zbus::interface(name = "org.kde.KWin.InputDevice")]
    impl Keyboard {
        #[zbus(property, name = "name")]
        fn name(&self) -> String {
            "Keys".into()
        }
        #[zbus(property, name = "keyboard")]
        fn keyboard(&self) -> bool {
            true
        }
    }
    pub struct Compositor(pub Shared);
    #[zbus::interface(name = "org.kde.KWin")]
    impl Compositor {
        #[zbus(name = "reconfigure")]
        fn reconfigure(&self) {
            let mut s = self.0.lock().unwrap();
            s["reconfigured"] = (s["reconfigured"].as_i64().unwrap_or(0) + 1).into();
        }
    }
    pub async fn serve(address: String, state: Shared) -> Vec<zbus::Connection> {
        let at = |name: &str| {
            zbus::connection::Builder::address(address.as_str())
                .unwrap()
                .name(name.to_owned())
                .unwrap()
        };
        let player = at("org.mpris.MediaPlayer2.mockplayer")
            .serve_at("/org/mpris/MediaPlayer2", Player(state.clone()))
            .unwrap();
        let klipper = at("org.kde.klipper")
            .serve_at("/klipper", Klipper(state.clone()))
            .unwrap();
        let kwin = at("org.kde.KWin")
            .serve_at("/org/kde/KWin/InputDevice", Manager)
            .unwrap()
            .serve_at("/org/kde/KWin/InputDevice/event5", Touchpad(state.clone()))
            .unwrap()
            .serve_at("/org/kde/KWin/InputDevice/event9", Keyboard)
            .unwrap()
            .serve_at("/KWin", Compositor(state))
            .unwrap();
        let mut all = vec![];
        for b in [player, klipper, kwin] {
            all.push(b.build().await.unwrap());
        }
        all
    }
    pub fn initial() -> Value {
        json!({"position":61_000_000,"clip":["from klipper","earlier"],"tap":false,"speed":0.0})
    }
}

#[test]
fn players_input_devices_and_klipper_on_a_private_bus() {
    let Some(b) = bench_on(json!({}), &[], true) else {
        eprintln!("dbus-daemon is not installed; skipping the private bus tools");
        return;
    };
    let shared: mock::Shared = std::sync::Arc::new(std::sync::Mutex::new(mock::initial()));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let address = format!("unix:path={}", b.path("fixture-bus").display());
    let _services = runtime.block_on(mock::serve(address, shared.clone()));
    let state = || shared.lock().unwrap().clone();

    assert_eq!(
        b.ok("now_playing", json!({}), None),
        "mockplayer: Playing \"Song\" by A from LP at 1:01 of 3:00"
    );
    assert_eq!(
        b.ok("seek_media", json!({"position_seconds":90}), Some("change")),
        "Moved mockplayer to 1:30."
    );
    assert_eq!(state()["position"], 90_000_000);
    assert!(
        b.fails("seek_media", json!({"position_seconds":5,"player":"vlc"}))
            .starts_with("No running player matches 'vlc'. Running: mockplayer")
    );

    assert_eq!(
        b.ok("input_devices", json!({}), None),
        "Touch Pad (touchpad): speed +0.0, natural scrolling off, tap to click off"
    );
    assert_eq!(
        b.ok(
            "set_input_device",
            json!({"device":"touchpad","tap_to_click":true,"pointer_speed":0.5}),
            Some("change")
        ),
        "Changed Touch Pad."
    );
    assert_eq!(
        (state()["tap"].clone(), state()["speed"].clone()),
        (json!(true), json!(0.5))
    );
    assert!(
        b.fails(
            "set_input_device",
            json!({"device":"touchpad","pointer_speed":3})
        )
        .contains("-1 (slowest)")
    );
    assert_eq!(
        b.ok(
            "set_key_repeat",
            json!({"delay_ms":300,"rate":30}),
            Some("change")
        ),
        "Key repeat updated: delay 300 ms, 30 per second."
    );
    assert_eq!(state()["reconfigured"], 1);
    assert_eq!(b.state()["kde"]["kcminputrc|Keyboard|RepeatRate"], "30");

    assert_eq!(b.ok("clipboard_text", json!({}), None), "from klipper");
    assert_eq!(
        b.ok("set_clipboard", json!({"text":"copied"}), Some("change")),
        "Clipboard set (6 characters)."
    );
    assert_eq!(
        b.ok("clipboard_history", json!({"limit":2}), None),
        "1. copied\n2. from klipper"
    );
    assert!(!b.calls().contains("wl-copy"));
    assert_eq!(
        b.fails("clipboard_history", json!({"limit":21})),
        "'limit' must be a whole number from 1 to 20."
    );
}
