use happy_bot_core::Settings;
use serde_json::{Value, json};
use std::path::Path;

/// An absolute home folder and other folder on the system that runs the test.
const HOME: &str = if cfg!(windows) {
    r"C:\synthetic\home"
} else {
    "/synthetic/home"
};
const BOOKS: &str = if cfg!(windows) { r"C:\Books" } else { "/Books" };

fn validate(raw: &Value) -> Result<Settings, String> {
    Settings::parse(raw.to_string().as_bytes(), Path::new(HOME))
}
fn in_home(name: &str) -> String {
    Path::new(HOME).join(name).display().to_string()
}

#[test]
fn matches_kde_rejections() {
    let inputs: Vec<Value> =
        serde_json::from_str(include_str!("../../../tests/reference/rejected.json")).unwrap();
    for (i, raw) in inputs.iter().enumerate() {
        assert!(
            validate(raw).is_err_and(|message| !message.is_empty()),
            "rejected case {i}"
        );
    }
}

#[test]
fn explicit_version_and_portable_calendar_policy() {
    for version in [json!(true), json!(1.0), json!(false), json!(2.0)] {
        assert!(validate(&json!({"version":version})).is_err_and(|m| m.contains("integer")));
    }
    for (schedule, ok) in [
        ("daily", true),
        ("Mon..Fri 08:30", true),
        ("*-*-* 07:30", true),
        ("every blue moon", false),
        ("09:30\nother", false),
        ("25:00", false),
    ] {
        let raw = json!({"routines":{"Morning":{"schedule":schedule,"request":"Check"}}});
        assert_eq!(validate(&raw).is_ok(), ok, "{schedule}");
    }
}

#[test]
fn upper_bounds_are_inclusive_and_deduplication_order_matters() {
    let mut books: Vec<_> = (0..200).map(|i| format!("book_{i}")).collect();
    books.push("book_1".into());
    let settings = validate(&json!({
        "library":{"books":books},
        "semantic_search":{"model":"potion-base-2M","folders":vec![BOOKS;32]},
        "storage":{"models":"~//Shelf","pictures":"~/Docs/../Café"},
        "ui":{"clock_zones":["UTC","Asia/Tokyo","Europe/London","America/Los_Angeles"]}
    }))
    .unwrap()
    .value;
    assert_eq!(settings.library.unwrap().books.len(), 200);
    assert_eq!(settings.semantic_search.folders, [BOOKS]);
    assert_eq!(
        settings.storage.models.as_deref(),
        Some(in_home("Shelf").as_str())
    );
    assert_eq!(
        settings.storage.pictures.as_deref(),
        Some(in_home("Café").as_str())
    );
}

#[cfg(windows)]
#[test]
fn home_folders_may_be_written_with_backslashes() {
    let settings = validate(&json!({"storage":{"models":r"~\Shelf"}}));
    assert_eq!(
        settings.unwrap().value.storage.models,
        Some(in_home("Shelf"))
    );
}

#[cfg(target_os = "linux")]
#[test]
fn named_user_expansion_needs_no_folder_access() {
    if let Ok(Some(user)) = nix::unistd::User::from_name("root") {
        let settings = validate(&json!({"storage":{"models":"~root//Shelf"}}))
            .unwrap()
            .value;
        assert_eq!(
            settings.storage.models.unwrap(),
            user.dir.join("Shelf").to_string_lossy()
        );
    }
}

#[test]
fn sensor_preferences_survive_reads_without_invented_temperature_limits() {
    let ui = validate(&json!({})).unwrap().value.ui;
    assert!(ui.notify_temperature);
    assert!(ui.sensor_rules.is_empty());

    let rules = json!({
        "hwmon:cpu/k10temp/temp1": {"mode":"recommended","note":"Cooling control"},
        "hwmon:cpu/k10temp/temp2": {"mode":"custom","high":97,"critical":101,"offset":-2.5},
        "hwmon:cpu/k10temp/temp3": {"mode":"ignore"}
    });
    let ui = validate(&json!({"ui":{"notify_temperature":false,"sensor_rules":rules}}))
        .unwrap()
        .value
        .ui;
    assert!(!ui.notify_temperature);
    assert_eq!(serde_json::to_value(ui.sensor_rules).unwrap(), rules);
}

#[test]
fn the_search_shortcut_is_a_short_key_combination_or_absent() {
    let shown = |ui: serde_json::Value| validate(&json!({ "ui": ui })).map(|v| v.value.ui);
    // Linux settings stay as they were: the field appears only once it was set.
    let ui = serde_json::to_value(shown(json!({})).unwrap()).unwrap();
    assert!(ui.get("search_shortcut").is_none());
    for good in ["Ctrl+Alt+Space", "Meta+F9", ""] {
        let ui = shown(json!({ "search_shortcut": good })).unwrap();
        assert_eq!(ui.search_shortcut.as_deref(), Some(good));
    }
    for bad in ["Ctrl + A", "Ctrl+\u{e4}", &"Ctrl+".repeat(9)] {
        assert!(shown(json!({ "search_shortcut": bad })).is_err(), "{bad}");
    }
}
