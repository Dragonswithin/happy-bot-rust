//! Process-level test of the KDE Connect phone tools against a mock KDE Connect service.
//!
//! A private `dbus-daemon` listens on the fixture bus address the daemon is started with,
//! and a zbus mock owns `org.kde.kdeconnect.daemon` there with one paired phone, its battery
//! and one answerable notification. `kdeconnect-cli` is a fake script that records its
//! arguments. Nothing reaches a real phone or the user's session bus. The test is skipped
//! when `dbus-daemon` is not installed.
use super::app_tools::{Step, script, start, turn};
use super::*;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

const DEVICE: &str = "/modules/kdeconnect/devices/abcdef0123456789";

struct Phone;
#[zbus::interface(name = "org.kde.kdeconnect.device")]
impl Phone {
    #[zbus(property, name = "name")]
    fn name(&self) -> String {
        "Fixture Phone".into()
    }
    #[zbus(property, name = "type")]
    fn kind(&self) -> String {
        "phone".into()
    }
    #[zbus(property, name = "isPaired")]
    fn paired(&self) -> bool {
        true
    }
}

struct Battery;
#[zbus::interface(name = "org.kde.kdeconnect.device.battery")]
impl Battery {
    #[zbus(property, name = "hasBattery")]
    fn present(&self) -> bool {
        true
    }
    #[zbus(property, name = "charge")]
    fn charge(&self) -> i32 {
        57
    }
    #[zbus(property, name = "isCharging")]
    fn charging(&self) -> bool {
        true
    }
}

struct Notifications(Arc<Mutex<Vec<(String, String)>>>);
#[zbus::interface(name = "org.kde.kdeconnect.device.notifications")]
impl Notifications {
    #[zbus(name = "activeNotifications")]
    fn active(&self) -> Vec<String> {
        vec!["n1".into()]
    }
    #[zbus(name = "sendReply")]
    fn send_reply(&self, reply_id: String, message: String) {
        self.0.lock().unwrap().push((reply_id, message));
    }
}

struct Notification;
#[zbus::interface(name = "org.kde.kdeconnect.device.notifications.notification")]
impl Notification {
    #[zbus(property, name = "appName")]
    fn app(&self) -> String {
        "Chat".into()
    }
    #[zbus(property, name = "title")]
    fn title(&self) -> String {
        "Ana".into()
    }
    #[zbus(property, name = "text")]
    fn text(&self) -> String {
        "Lunch?".into()
    }
    #[zbus(property, name = "replyId")]
    fn reply_id(&self) -> String {
        "r1".into()
    }
}

struct Bus(Child);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn private_bus(root: &Path) -> Option<Bus> {
    let program = ["/usr/bin/dbus-daemon", "/bin/dbus-daemon"]
        .into_iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())?;
    let socket = root.join("fixture-bus");
    let config = root.join("bus.conf");
    fs::write(
        &config,
        format!(
            "<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
            socket.display()
        ),
    )
    .unwrap();
    let child = Command::new(program)
        .arg(format!("--config-file={}", config.display()))
        .arg("--nofork")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let bus = Bus(child);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !socket.exists() {
        assert!(Instant::now() < deadline, "the fixture bus did not start");
        thread::sleep(Duration::from_millis(10));
    }
    Some(bus)
}

#[test]
fn phone_tools_use_kde_connect_and_ask_before_messaging_others() {
    let root = make_root();
    let r = root.path().to_owned();
    let Some(_bus) = private_bus(&r) else {
        eprintln!("dbus-daemon is not installed; skipping the KDE Connect test");
        return;
    };
    let replies = Arc::new(Mutex::new(Vec::new()));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _service = runtime.block_on(async {
        zbus::connection::Builder::address(
            format!("unix:path={}/fixture-bus", r.display()).as_str(),
        )
        .unwrap()
        .name("org.kde.kdeconnect.daemon")
        .unwrap()
        .serve_at(DEVICE, Phone)
        .unwrap()
        .serve_at(format!("{DEVICE}/battery"), Battery)
        .unwrap()
        .serve_at(
            format!("{DEVICE}/notifications"),
            Notifications(replies.clone()),
        )
        .unwrap()
        .serve_at(format!("{DEVICE}/notifications/n1"), Notification)
        .unwrap()
        .build()
        .await
        .unwrap()
    });
    script(
        &r,
        "kdeconnect-cli",
        r#"echo "$@" >>kdc.log
case "$*" in
"--list-available --id-name-only"|"--list-devices --id-name-only") echo 'abcdef0123456789 Listed Name';;
esac"#,
    );
    let (d, model) = start(root, &[]);
    let (results, _) = turn(
        &d,
        &model,
        &[
            Step("list_phone_devices", json!({}), None),
            Step("ring_phone", json!({}), None),
            Step("ping_device", json!({"message":"hello"}), None),
            Step("send_to_device", json!({"text":"a note"}), None),
            Step(
                "send_to_device",
                json!({"text":"x","file_or_url":"https://example.org/"}),
                None,
            ),
            Step("phone_notifications", json!({"device":"fixture"}), None),
            Step("ring_phone", json!({"device":"tablet"}), None),
            Step(
                "reply_to_phone_notification",
                json!({"id":"n1","message":"Yes"}),
                Some("allow"),
            ),
            Step(
                "send_sms",
                json!({"phone_number":"+1 555 0100","message":"Hi"}),
                Some("deny"),
            ),
        ],
    );
    let texts: Vec<&str> = results
        .iter()
        .map(|r| r["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts[0],
        "Fixture Phone (phone, battery 57%, charging): reachable, KDE Connect ID abcdef0123456789"
    );
    assert_eq!(texts[1], "Ringing Fixture Phone.");
    assert_eq!(texts[2], "Sent a ping to Fixture Phone.");
    assert_eq!(texts[3], "Sent the text to Fixture Phone.");
    assert_eq!(texts[4], "give exactly one of 'text' or 'file_or_url'");
    assert_eq!(texts[5], "[n1] Chat: Ana: Lunch? (can reply)");
    assert_eq!(
        texts[6],
        "no reachable device matches 'tablet'. Reachable: Fixture Phone (phone, battery 57%, charging). \
         Name one with 'device'."
    );
    assert_eq!(texts[7], "Replied to Chat (Ana) through Fixture Phone.");
    assert_eq!(results[8]["ok"], false);
    assert_eq!(
        *replies.lock().unwrap(),
        [("r1".to_owned(), "Yes".to_owned())]
    );
    let log = fs::read_to_string(d.root.path().join("kdc.log")).unwrap();
    let actions: Vec<&str> = log
        .lines()
        .filter(|l| !l.contains("--id-name-only"))
        .collect();
    assert_eq!(
        actions,
        [
            "--device abcdef0123456789 --ring",
            "--device abcdef0123456789 --ping-msg hello",
            "--device abcdef0123456789 --share-text a note",
        ]
    );
}
