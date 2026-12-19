//! Bus tools of `system_tools` against session-bus stand-ins.
//!
//! `mock` serves an MPRIS player, Klipper and KWin's input devices and
//! compositor on the private `dbus-daemon` that `bench_on` starts, keeping
//! their state in one shared JSON value the test inspects after each turn.
//! The case is skipped when `dbus-daemon` is not installed.
use super::*;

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
