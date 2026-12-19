//! Window, workspace, layout, panel and widget tools through assistant turns,
//! verified against the mock compositor and shell state (`desktop.rs` harness).
use super::desktop::{call, failed, geometry, ok, start, window};
use super::*;

#[test]
fn windows_workspaces_and_layouts_change_the_compositor_state() {
    let Some((model, d, desk)) = start() else {
        return;
    };
    let listing = ok(&call(&d, &model, "list_windows", json!({}), None));
    assert!(listing.contains("id {f1}  firefox  \"Mozilla Firefox\"  700x500 at 100,80 on DP-1  desktop Desktop 1  [active]"), "{listing}");
    // gate.windows.left-and-right: both rectangles are read back from the compositor.
    ok(&call(
        &d,
        &model,
        "arrange_window",
        json!({"window":"firefox","layout":"left"}),
        None,
    ));
    ok(&call(
        &d,
        &model,
        "arrange_window",
        json!({"window":"konsole","layout":"right"}),
        None,
    ));
    let s = desk.read();
    assert_eq!(geometry(window(&s, "{f1}")), [0, 0, 960, 1036]);
    assert_eq!(geometry(window(&s, "{k1}")), [960, 0, 960, 1036]);
    let text = failed(&call(
        &d,
        &model,
        "focus_window",
        json!({"window":"{gone}"}),
        None,
    ));
    assert!(
        text.starts_with("no window matches '{gone}'. Use an id from this list:\nid {f1}"),
        "{text}"
    );
    assert_eq!(desk.read()["kwin"]["active"], "{f1}");
    ok(&call(
        &d,
        &model,
        "focus_window",
        json!({"window":"kate"}),
        None,
    ));
    assert_eq!(desk.read()["kwin"]["active"], "{x1}");
    let active = ok(&call(&d, &model, "active_window", json!({}), None));
    assert!(
        active.starts_with("id: {x1}\ntitle: notes.txt — Kate\napp: org.kde.kate\npid: 4343\n"),
        "{active}"
    );
    assert!(
        active.contains(
            "\nactive: True\nscreen: DP-1\ndesktop: Desktop 1\nThis is the focused window."
        )
    );
    let text = failed(&call(
        &d,
        &model,
        "move_resize_window",
        json!({"window":"{x1}","width":40}),
        None,
    ));
    assert_eq!(text, "'width' must be at least 50 pixels");
    ok(&call(
        &d,
        &model,
        "set_window_state",
        json!({"window":"{x1}","minimized":true,"desktop":2}),
        None,
    ));
    let s = desk.read();
    assert_eq!(window(&s, "{x1}")["minimized"], true);
    assert_eq!(window(&s, "{x1}")["desktops"], json!(["d2"]));
    let undone = ok(&call(&d, &model, "undo_change", json!({}), None));
    assert!(
        undone.starts_with("Put the window back: id {x1}"),
        "{undone}"
    );
    assert_eq!(window(&desk.read(), "{x1}")["minimized"], false);
    let still = ok(&call(
        &d,
        &model,
        "close_window",
        json!({"window":"kwrite"}),
        None,
    ));
    assert!(
        still.starts_with("Still open after asking it to close"),
        "{still}"
    );
    // gate.windows.close-named
    let closed = ok(&call(
        &d,
        &model,
        "close_window",
        json!({"window":"Kate"}),
        None,
    ));
    assert!(closed.starts_with("Closed: id {x1}"));
    assert_eq!(window(&desk.read(), "{x1}")["closed"], true);
    // gate.desktop.new-desktop: the new desktop exists and the current one is kept.
    ok(&call(
        &d,
        &model,
        "desktop_action",
        json!({"action":"create","name":"Office"}),
        None,
    ));
    let s = desk.read();
    assert_eq!(s["desktops"][2]["name"], "Office");
    assert_eq!(s["current"], "d1");
    ok(&call(
        &d,
        &model,
        "desktop_action",
        json!({"action":"switch","desktop":"work"}),
        None,
    ));
    assert_eq!(desk.read()["current"], "d2");
    ok(&call(
        &d,
        &model,
        "activity_action",
        json!({"action":"create","name":"Focus"}),
        None,
    ));
    ok(&call(
        &d,
        &model,
        "activity_action",
        json!({"action":"switch","name":"focus"}),
        None,
    ));
    assert_eq!(desk.read()["activities"]["current"], "act-2");
    let all = ok(&call(&d, &model, "list_workspaces", json!({}), None));
    assert_eq!(
        all,
        "Virtual desktops: 1. Desktop 1, 2. Work (current), 3. Office\nActivities: Default, Focus (current)"
    );
    ok(&call(
        &d,
        &model,
        "show_desktop",
        json!({"show":true}),
        None,
    ));
    assert_eq!(desk.read()["kwin"]["showingDesktop"], true);
    let saved = ok(&call(
        &d,
        &model,
        "save_layout",
        json!({"name":"coding","apps":["firefox"]}),
        None,
    ));
    assert_eq!(saved, "Saved the layout 'coding' with 1 windows: firefox");
    let config: Value = serde_json::from_slice(
        &fs::read(d.root.path().join("config/happy-bot/config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(config["layouts"]["coding"][0]["width"], 960);
    ok(&call(
        &d,
        &model,
        "move_resize_window",
        json!({"window":"{f1}","x":300,"width":600}),
        None,
    ));
    assert_eq!(geometry(window(&desk.read(), "{f1}")), [300, 0, 600, 1036]);
    assert_eq!(
        ok(&call(
            &d,
            &model,
            "restore_layout",
            json!({"name":"coding"}),
            None
        )),
        "Placed 1 windows (firefox)."
    );
    assert_eq!(geometry(window(&desk.read(), "{f1}")), [0, 0, 960, 1036]);
    assert_eq!(
        ok(&call(&d, &model, "list_layouts", json!({}), None)),
        "coding: firefox"
    );
    failed(&call(
        &d,
        &model,
        "delete_layout",
        json!({"name":"coding"}),
        Some("deny"),
    ));
    ok(&call(
        &d,
        &model,
        "delete_layout",
        json!({"name":"coding"}),
        Some("allow"),
    ));
    assert_eq!(
        ok(&call(&d, &model, "list_layouts", json!({}), None)),
        "No layouts are saved."
    );
    let closed = ok(&call(
        &d,
        &model,
        "close_other_windows",
        json!({"keep":["firefox"]}),
        None,
    ));
    assert!(
        closed.contains("org.kde.konsole: ~ : bash — Konsole"),
        "{closed}"
    );
    assert_eq!(window(&desk.read(), "{f1}")["closed"], Value::Null);
    assert_eq!(
        ok(&call(&d, &model, "pick_color", json!({}), None)),
        "#3366cc"
    );
}

#[test]
fn panels_and_widgets_are_read_back_from_the_shell() {
    let Some((model, d, desk)) = start() else {
        return;
    };
    let panels = ok(&call(&d, &model, "list_panels", json!({}), None));
    assert_eq!(
        panels,
        "panel 2 on screen 0: bottom edge, center-aligned, 44 px thick, floating, hiding none, length fill, 0 widgets"
    );
    let moved = ok(&call(
        &d,
        &model,
        "change_panel",
        json!({"location":"left","height":36}),
        None,
    ));
    assert!(
        moved.starts_with("Done. Plasma now shows panel 2 on screen 0: left edge"),
        "{moved}"
    );
    assert_eq!(desk.read()["plasma"]["panels"][0]["height"], 36);
    desk.edit(|s| s["plasma"]["stuck"] = json!(["location"]));
    let stuck = failed(&call(
        &d,
        &model,
        "change_panel",
        json!({"panel":"2","location":"top"}),
        None,
    ));
    assert!(
        stuck.starts_with("Plasma did not apply all of it: location is 'left', not 'top'."),
        "{stuck}"
    );
    let listed = ok(&call(
        &d,
        &model,
        "list_widgets",
        json!({"filter":"clock"}),
        None,
    ));
    assert!(
        listed.contains("On the desktop of screen 0: org.kde.plasma.notes (id 7)"),
        "{listed}"
    );
    assert!(listed.ends_with("Plasma can add 2 widgets matching 'clock': org.kde.plasma.analogclock, org.kde.plasma.digitalclock"));
    let ambiguous = failed(&call(
        &d,
        &model,
        "add_widget",
        json!({"widget":"clock"}),
        None,
    ));
    assert!(ambiguous.starts_with("several widgets match 'clock'"));
    let added = ok(&call(
        &d,
        &model,
        "add_widget",
        json!({"widget":"analogclock","panel":"2"}),
        None,
    ));
    assert_eq!(
        added,
        "Added org.kde.plasma.analogclock to panel 2 (left edge) (widget id 100)."
    );
    assert_eq!(
        desk.read()["plasma"]["panels"][0]["widgets"][0]["type"],
        "org.kde.plasma.analogclock"
    );
    ok(&call(
        &d,
        &model,
        "configure_widget",
        json!({"id":100,"settings":{"Appearance/showSeconds":true}}),
        None,
    ));
    assert_eq!(
        desk.read()["plasma"]["panels"][0]["widgets"][0]["config"]["Appearance"]["showSeconds"],
        true
    );
    desk.edit(|s| s["plasma"]["panels"][0]["widgets"][0]["rejects"] = json!(["General/locked"]));
    let kept = failed(&call(
        &d,
        &model,
        "configure_widget",
        json!({"id":100,"settings":{"locked":"yes"}}),
        None,
    ));
    assert_eq!(kept, "Plasma did not keep: locked");
    ok(&call(
        &d,
        &model,
        "configure_widget",
        json!({"id":100,"open_settings":true}),
        None,
    ));
    assert_eq!(
        desk.read()["plasma"]["panels"][0]["widgets"][0]["settingsOpened"],
        true
    );
    // Undoing an added widget removes it, so it needs approval like remove_widget.
    let undo = ok(&call(&d, &model, "undo_change", json!({}), Some("allow")));
    assert_eq!(
        undo,
        "Removed org.kde.plasma.analogclock from panel 2 (left edge)."
    );
    assert_eq!(desk.read()["plasma"]["panels"][0]["widgets"], json!([]));
    failed(&call(
        &d,
        &model,
        "remove_widget",
        json!({"id":7}),
        Some("deny"),
    ));
    assert_eq!(desk.read()["plasma"]["desktops"][0]["widgets"][0]["id"], 7);
    ok(&call(
        &d,
        &model,
        "remove_widget",
        json!({"id":7}),
        Some("allow"),
    ));
    assert_eq!(desk.read()["plasma"]["desktops"][0]["widgets"], json!([]));
}
