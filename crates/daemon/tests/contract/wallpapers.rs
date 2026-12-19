//! The wallpaper picker, `set_wallpaper` and `wallpaper_choices` against an
//! isolated daemon. Wallpapers live in the test's XDG data folders; the fake
//! `plasma-apply-wallpaperimage` and `qdbus6` from `picture_fixture.rs` record what
//! the desktop was asked, so the real wallpaper never changes.
use super::picture_fixture::{PNG, home, launch};
use super::*;

#[test]
fn the_wallpaper_picker_sets_only_listed_wallpapers() {
    let d = launch(json!({"agent":{"serve_tools":true}}), |root| {
        let package = root.join("share/wallpapers/Next");
        fs::create_dir_all(package.join("contents/images")).unwrap();
        fs::write(
            package.join("metadata.json"),
            r#"{"KPlugin":{"Name":"Next"}}"#,
        )
        .unwrap();
        fs::write(package.join("contents/images/1920x1080.png"), PNG).unwrap();
        fs::create_dir_all(root.join("data/wallpapers")).unwrap();
        fs::write(root.join("data/wallpapers/blue_sky.png"), PNG).unwrap();
    });
    let package = d.root.path().join("share/wallpapers/Next");
    let listed = d.post(
        "/tools/run",
        json!({"name":"wallpaper_choices","arguments":{}}),
        200,
    );
    assert_eq!(listed["succeeded"], true, "{listed}");
    let text: Value = serde_json::from_str(listed["text"].as_str().unwrap()).unwrap();
    let names: Vec<_> = text["wallpapers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Next", "blue sky"]);
    assert!(
        !listed["text"]
            .as_str()
            .unwrap()
            .contains(d.root.path().to_str().unwrap()),
        "no paths for the model"
    );
    let none = d.post(
        "/tools/run",
        json!({"name":"wallpaper_choices","arguments":{"query":"mountain"}}),
        200,
    );
    assert!(
        none["text"]
            .as_str()
            .unwrap()
            .starts_with("No wallpaper on this computer matches that.")
    );

    let outside = d.post("/wallpapers/set", json!({"target":"/etc/hostname"}), 400);
    assert_eq!(
        outside["error"],
        "That is not one of the wallpapers on this computer."
    );
    let set = d.post("/wallpapers/set", json!({"target":package}), 200);
    assert_eq!(
        set["message"],
        format!("Wallpaper set to {}.", package.display())
    );
    assert_eq!(
        fs::read_to_string(home(&d).join("applied")).unwrap().trim(),
        package.to_str().unwrap()
    );
    let actions =
        fs::read_to_string(d.root.path().join("runtime/happy-bot/actions.jsonl")).unwrap();
    assert!(
        actions.contains("ran from the wallpaper picker"),
        "{actions}"
    );
    let journal =
        fs::read_to_string(d.root.path().join("runtime/happy-bot/undo.jsonl")).unwrap_or_default();
    assert!(
        journal.is_empty(),
        "nothing was shown before, so nothing to undo"
    );

    // A slideshow through the tool, recorded for undo with the picture shown before.
    let folder = d.root.path().join("data/wallpapers");
    let slideshow = d.post(
        "/tools/run",
        json!({"name":"set_wallpaper","arguments":{"folder":folder,"interval_minutes":5}}),
        200,
    );
    assert_eq!(slideshow["succeeded"], true, "{slideshow}");
    assert!(
        slideshow["text"]
            .as_str()
            .unwrap()
            .ends_with("changing every 5 minutes.")
    );
    let script = fs::read_to_string(home(&d).join("slideshow.js")).unwrap();
    assert!(script.contains("var interval = 300;") && script.contains(folder.to_str().unwrap()));
    let journal = fs::read_to_string(d.root.path().join("runtime/happy-bot/undo.jsonl")).unwrap();
    assert!(
        journal.contains("\"kind\":\"wallpaper\"") && journal.contains(package.to_str().unwrap())
    );
    let both = d.post(
        "/tools/run",
        json!({"name":"set_wallpaper","arguments":{"image":"/a.png","folder":"/b"}}),
        200,
    );
    assert_eq!(
        both["text"],
        "give either 'image' (one picture) or 'folder' (a slideshow of its pictures)"
    );
    let private = d.post(
        "/tools/run",
        json!({"name":"set_wallpaper","arguments":{"folder":d.root.path().join("data/happy-bot")}}),
        200,
    );
    assert_eq!(private["succeeded"], false);
    drop(d);

    let d = launch(
        json!({"agent":{"disabled_tool_groups":["system"]}}),
        |root| {
            fs::create_dir_all(root.join("data/wallpapers")).unwrap();
            fs::write(root.join("data/wallpapers/blue_sky.png"), PNG).unwrap();
        },
    );
    let target = d.root.path().join("data/wallpapers/blue_sky.png");
    let off = d.post("/wallpapers/set", json!({"target":target}), 400);
    assert_eq!(
        off["error"],
        "Changing the wallpaper is switched off in Happy Bot's settings."
    );
    assert!(!home(&d).join("applied").exists());
}
