//! Windows, displays, sound and the quick settings on Windows, used by a scripted
//! model and through the app's own requests.
//!
//! The windows that are moved here belong to PowerShell programs that the test
//! starts, and are measured without the daemon. A computer without a sound device
//! must say so; the test machine sets `HAPPY_BOT_SOUND_REQUIRED` because it has one.
//! A radio is switched only while no network hangs on it.
//! On Linux `contract/desktop.rs` and `contract/turns.rs` cover the same tools.
use super::harness::{Daemon, Desk, home};
use happy_bot_platform::{
    displays,
    mixer::{self, Side},
    outputs, power,
    radios::{self, Kind},
    window::{self, Window},
};
use serde_json::{Value, json};
use std::{
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::{Mutex, MutexGuard},
    thread::sleep,
    time::{Duration, Instant},
};

/// One test at a time uses the screen.
fn screen() -> MutexGuard<'static, ()> {
    static SCREEN: Mutex<()> = Mutex::new(());
    SCREEN.lock().unwrap_or_else(|e| e.into_inner())
}
/// A program with one window. `asks` makes it ask back instead of closing.
struct Program {
    child: Child,
    title: String,
}
impl Program {
    fn start(title: &str, asks: bool) -> Self {
        const NO_CONSOLE: u32 = 0x0800_0000;
        let question = r#"$form.Add_FormClosing({
            $_.Cancel = $true
            [void][Windows.Forms.MessageBox]::Show($form, 'Save it?', 'Happy Bot question')
        })"#;
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms
            $form = New-Object Windows.Forms.Form
            $form.Text = '{title}'
            $form.StartPosition = 'Manual'
            $form.Location = '140,110'
            $form.Size = '560,420'
            {}
            [Windows.Forms.Application]::Run($form)",
            if asks { question } else { "" }
        );
        let child = Command::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"])
            .arg(script)
            .stdin(Stdio::null())
            .creation_flags(NO_CONSOLE)
            .spawn()
            .unwrap();
        let program = Self {
            child,
            title: title.to_owned(),
        };
        assert!(
            wait(30, || program.window().is_some()),
            "{title} did not open: {:#?}",
            window::list()
        );
        program
    }
    fn window(&self) -> Option<Window> {
        window::list().into_iter().find(|w| w.title == self.title)
    }
    fn now(&self) -> Window {
        self.window().expect("the window is open")
    }
}
impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
fn wait(seconds: u64, ready: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(seconds);
    while !ready() {
        if Instant::now() >= until {
            return false;
        }
        sleep(Duration::from_millis(50));
    }
    true
}

#[test]
fn a_window_is_arranged_and_put_back() {
    let _screen = screen();
    let (d, one) = (Desk::new(), Program::start("Happy Bot Alpha", false));
    let other = Program::start("Happy Bot Beta", false);
    let list = d.quiet("list_windows", json!({}));
    println!("{list}");
    let start = one.now();
    let line = format!(
        "id {}  powershell  \"Happy Bot Alpha\"  {}x{} at {},{} on DISPLAY",
        start.id, start.frame.width, start.frame.height, start.frame.x, start.frame.y
    );
    assert!(list.contains(&line), "{line}");
    assert!(!list.contains("ui_snapshot") && !list.contains("  desktop "));
    // Two windows match, so neither moves.
    let many = d.refused(
        "arrange_window",
        json!({"window":"Happy Bot","layout":"left"}),
    );
    assert!(
        many.contains("windows match") && many.contains("Beta"),
        "{many}"
    );
    assert_eq!(one.now().frame, start.frame);
    let area = displays::list()[0].area;
    let left = json!({"window":"happy bot alpha","layout":"left"});
    let said = d.quiet("arrange_window", left);
    assert!(said.starts_with("Placed left: id "), "{said}");
    let there = one.now().frame;
    assert_eq!((there.x, there.y), (area.x, area.y));
    assert_eq!((there.width, there.height), (area.width / 2, area.height));
    let place = json!({"window":start.id.to_string(),"x":area.x + 30,"width":500});
    d.quiet("move_resize_window", place);
    let moved = one.now().frame;
    assert_eq!((moved.x, moved.width), (area.x + 30, 500));
    assert_eq!((moved.y, moved.height), (there.y, there.height));
    let full = json!({"window":"Alpha","layout":"maximize","screen":"display1"});
    d.quiet("arrange_window", full);
    assert!(one.now().maximized);
    d.quiet(
        "set_window_state",
        json!({"window":"Alpha","minimized":true}),
    );
    assert!(one.now().minimized);
    // Each step back, the latest first.
    d.undo();
    assert!(one.now().maximized && !one.now().minimized);
    d.undo();
    assert_eq!(one.now().frame, moved);
    d.undo();
    assert_eq!(one.now().frame, there);
    d.undo();
    assert_eq!(one.now().frame, start.frame);
    // What Windows cannot do is refused instead of ignored.
    let state = json!({"window":"Alpha","fullscreen":true});
    let no = d.refused("set_window_state", state);
    assert!(no.contains("fullscreen"), "{no}");
    let screen = json!({"window":"Alpha","layout":"left","screen":"DP-7"});
    let no = d.refused("arrange_window", screen);
    assert!(
        no.contains("no screen named DP-7") && no.contains("DISPLAY1"),
        "{no}"
    );
    let top = json!({"window":"Alpha","keep_above":true});
    d.quiet("set_window_state", top);
    assert!(one.now().above);
    d.undo();
    assert!(!one.now().above);
    drop(other);
}

#[test]
fn a_window_comes_forward_and_closes() {
    let _screen = screen();
    let (d, asks) = (Desk::new(), Program::start("Happy Bot Asking", true));
    let mut plain = Program::start("Happy Bot Plain", false);
    for program in [&asks, &plain, &asks] {
        let said = d.quiet("focus_window", json!({"window":program.title}));
        assert!(said.starts_with("Focused: id "), "{said}");
        assert!(program.now().active);
        let active = d.quiet("active_window", json!({}));
        assert!(
            active.contains(&format!("title: {}", program.title))
                && active.contains("active: True"),
            "{active}"
        );
    }
    let found = d.quiet("find_window_with_text", json!({"text":"bot plain"}));
    assert!(found.contains("Happy Bot Plain") && !found.contains("Asking"));
    let said = d.quiet("close_window", json!({"window":"Happy Bot Plain"}));
    assert!(said.starts_with("Closed: "), "{said}");
    assert!(plain.window().is_none());
    plain.child.wait().unwrap();
    let said = d.quiet("close_window", json!({"window":"Happy Bot Asking"}));
    assert!(
        said.starts_with("Still open") && said.contains("Happy Bot question"),
        "{said}"
    );
    assert!(asks.window().is_some());
    let gone = d.refused("focus_window", json!({"window":"Happy Bot Plain"}));
    assert!(gone.contains("no window matches"), "{gone}");
}

#[test]
fn all_windows_are_kept_hidden_and_closed_together() {
    let _screen = screen();
    let (d, one) = (Desk::new(), Program::start("Happy Bot Layout", false));
    let start = one.now().frame;
    let said = d.quiet("save_layout", json!({"name":"Work","apps":["powershell"]}));
    assert!(said.contains("Saved the layout 'Work'"), "{said}");
    let place = json!({"window":"Happy Bot Layout","layout":"bottom-right"});
    d.quiet("arrange_window", place);
    assert_ne!(one.now().frame, start);
    let said = d.quiet("restore_layout", json!({"name":"Work"}));
    assert!(said.contains("Placed 1 windows (powershell)"), "{said}");
    assert_eq!(one.now().frame, start);
    assert!(
        d.quiet("list_layouts", json!({}))
            .contains("Work: powershell")
    );
    d.allowed("delete_layout", json!({"name":"Work"}));
    assert!(!d.quiet("list_layouts", json!({})).contains("Work"));

    d.quiet("show_desktop", json!({"show":true}));
    assert!(one.now().minimized);
    d.quiet("show_desktop", json!({"show":false}));
    assert!(wait(5, || !one.now().minimized));
    assert_eq!(one.now().frame, start);

    // Every other window that is open here stays.
    let others: Vec<String> = window::list()
        .into_iter()
        .map(|w| w.title)
        .filter(|title| *title != one.title)
        .collect();
    let said = d.quiet("close_other_windows", json!({"keep":others}));
    assert!(
        said.starts_with("Asked 1 windows") && said.contains("Happy Bot Layout"),
        "{said}"
    );
    assert!(wait(5, || one.window().is_none()));
}

#[test]
fn a_display_changes_its_resolution_and_back() {
    let _screen = screen();
    let d = Desk::new();
    let before = displays::list()[0].clone();
    let list = d.quiet("list_displays", json!({}));
    println!("{list}");
    assert!(list.starts_with(&before.name) && list.contains(", primary"));
    let size = |mode: displays::Mode| format!("{}x{}", mode.width, mode.height);
    assert!(list.contains(&size(before.mode)), "{list}");
    let no = d.refused(
        "set_display_mode",
        json!({"display":before.name,"resolution":"1234x567"}),
    );
    assert!(
        no.contains("has no mode 1234x567. It offers: ") && no.contains(&size(before.mode)),
        "{no}"
    );
    d.refused("set_display_mode", json!({"scale":1.5}));
    d.refused("set_display_mode", json!({"display":before.name}));
    let modes = displays::modes(&before.name);
    let other = modes.iter().rev().find(|m| {
        m.width >= 1024 && (m.width, m.height) != (before.mode.width, before.mode.height)
    });
    let Some(other) = other else {
        println!("NOT CHECKED: this display has one resolution only.");
        return;
    };
    let wanted = json!({"display":before.name,"resolution":size(*other)});
    let said = d.quiet("set_display_mode", wanted);
    println!("{said}");
    let there = displays::list()[0].mode;
    d.undo();
    assert_eq!((there.width, there.height), (other.width, other.height));
    assert_eq!(displays::list()[0].mode, before.mode);
}

#[test]
fn a_display_is_turned_off_and_on() {
    let _screen = screen();
    let d = Desk::new();
    let all = outputs::list().unwrap();
    let names: Vec<_> = all.iter().filter_map(|o| o.display.as_deref()).collect();
    let no = d.refused("configure_displays", json!({"disable":names}));
    assert!(no.contains("at least one must stay on"), "{no}");
    let no = d.refused("configure_displays", json!({"disable":["DISPLAY99"]}));
    assert!(no.contains("instead of 'DISPLAY99': DISPLAY1"), "{no}");
    d.refused("configure_displays", json!({}));
    d.refused("configure_displays", json!({"disable":"DISPLAY1"}));
    assert_eq!(outputs::list().unwrap(), all);
    let Some(second) = displays::list().into_iter().find(|d| !d.primary) else {
        println!("NOT CHECKED: this computer has one display only.");
        return;
    };
    let same = |o: &&outputs::Output| o.display.as_ref() == Some(&second.name);
    let output = all.iter().find(same).unwrap();
    let off = d.quiet("configure_displays", json!({"disable":[second.name]}));
    let left = displays::list().len();
    let listed = d.quiet("list_displays", json!({}));
    // The name in the list of displays that are off turns it on again.
    let on = d.quiet("configure_displays", json!({"enable":[output.name]}));
    println!("{off}\n{listed}\n{on}");
    assert_eq!(left, names.len() - 1);
    assert!(
        off.starts_with("Displays now: ") && off.contains(" off"),
        "{off}"
    );
    assert!(listed.contains(&format!("\n{}", output.name)) && listed.contains(": off"));
    assert!(!on.contains(" off"), "{on}");
    assert_eq!(displays::list().len(), names.len());
}

#[test]
fn a_radio_is_switched_or_missing() {
    let d = Desk::new();
    d.refused("set_radio", json!({"radio":"fm","enabled":true}));
    for (name, word, kind) in [
        ("wifi", "Wi-Fi", Kind::Wifi),
        ("bluetooth", "Bluetooth", Kind::Bluetooth),
    ] {
        let wanted = |on: bool| json!({"radio":name,"enabled":on});
        let Some(before) = radios::on(kind).unwrap() else {
            let no = d.refused("set_radio", wanted(true));
            assert!(
                no.contains(&format!("This computer has no {word}.")),
                "{no}"
            );
            println!("NOT CHECKED: this computer has no {word}.");
            continue;
        };
        if radios::network().unwrap().is_some() && kind == Kind::Wifi {
            println!("NOT CHECKED: Wi-Fi is in use.");
            continue;
        }
        let said = d.quiet("set_radio", wanted(!before));
        let there = radios::on(kind).unwrap();
        d.quiet("set_radio", wanted(before));
        assert_eq!(there, Some(!before), "{said}");
        assert_eq!(radios::on(kind).unwrap(), Some(before));
    }
}

#[test]
fn the_volume_follows_the_model_the_page_and_the_search_bar() {
    let d = Desk::new();
    let settings = d.daemon.get("/quick-settings");
    println!("{settings}");
    assert_eq!(settings["battery"].is_null(), power::battery().is_none());
    // The page leaves out what is not there.
    for absent in ["brightness", "night_light"] {
        assert!(settings[absent].is_null(), "{settings}");
    }
    for (name, kind) in [("wifi", Kind::Wifi), ("bluetooth", Kind::Bluetooth)] {
        let on = radios::on(kind).unwrap();
        assert_eq!(settings[name]["on"].as_bool(), on, "{settings}");
    }
    let rows = |text: &str| -> Vec<Value> {
        let reply = d.daemon.get(&format!("/quick?q={text}&scope=commands"));
        let rows = reply["results"].as_array().unwrap().iter();
        rows.filter(|r| r["action"]["type"] == "command")
            .cloned()
            .collect()
    };
    let typed = rows("volume%2035");
    assert_eq!(typed[0]["title"], "Set the volume to 35%");
    assert!(rows("volume%20120").is_empty());
    assert_eq!(rows("wifi%20off").len(), 1);
    for absent in ["night%20light%20on", "dark%20mode"] {
        assert!(rows(absent).is_empty(), "{absent}");
    }
    assert_eq!(rows("lock")[0]["title"], "Lock the screen");
    println!("{}", d.quiet("list_audio_devices", json!({})));
    let post = |setting: &str, value: Value| {
        let change = json!({"setting":setting,"value":value});
        d.daemon.send("POST", "/quick-settings", &change)
    };
    let Ok(before) = mixer::level(Side::Output) else {
        let required = std::env::var_os("HAPPY_BOT_SOUND_REQUIRED").is_some();
        assert!(!required, "there is no sound device");
        println!("NOT CHECKED: this computer has no sound device.");
        assert!(settings["volume"].is_null(), "{settings}");
        let no = d.refused("set_volume", json!({"percent":30}));
        assert!(no.contains("no sound output"), "{no}");
        assert_eq!(post("volume", json!(30)).0, 404);
        return;
    };
    let now = || mixer::level(Side::Output).unwrap();
    assert_eq!(settings["volume"]["percent"], before.percent);
    let said = d.quiet("set_volume", json!({"percent":42,"mute":false}));
    let changed = now();
    let page = post("volume", json!(21));
    let slid = now();
    let (muted, _) = post("mute", json!(true));
    let quiet = now();
    let action = json!({"action":typed[0]["action"]});
    let (sent, _) = d.daemon.send("POST", "/quick/activate", &action);
    let commanded = now();
    d.undo();
    d.undo();
    d.undo();
    d.undo();
    let after = now();
    mixer::set(Side::Output, Some(before.percent), Some(before.muted)).unwrap();
    assert_eq!(said, "Volume 42%.");
    assert!(changed.percent == 42 && !changed.muted);
    assert_eq!((page.0, &page.1["volume"]["percent"]), (200, &json!(21)));
    assert!(slid.percent == 21 && muted == 200 && quiet.muted);
    assert_eq!((sent, commanded.percent), (200, 35));
    assert_eq!(after, before);
    let no = d.refused("set_volume", json!({"percent":120}));
    assert!(no.contains("between 0 and 100"), "{no}");
}

#[test]
fn leaving_windows_has_to_be_confirmed() {
    let d = Daemon::start(home(), &Value::Null);
    for action in ["logout", "restart", "shutdown"] {
        let asked = json!({"action":action});
        let (status, reply) = d.send("POST", "/quick-settings/session", &asked);
        assert_eq!(status, 400, "{reply}");
        let said = reply["error"].as_str().unwrap();
        assert!(said.contains("Confirm it first"), "{said}");
    }
    let nonsense = json!({"action":"explode","confirmed":true});
    assert_eq!(d.send("POST", "/quick-settings/session", &nonsense).0, 400);
}

#[test]
fn players_are_named_or_missing() {
    let d = Desk::new();
    let said = d.quiet("now_playing", json!({}));
    println!("{said}");
    let nobody = json!({"action":"pause","player":"no such player"});
    let no = d.refused("media_control", nobody);
    assert!(no.contains("No matching media player"), "{no}");
    d.refused("seek_media", json!({"position_seconds":-1}));
}
