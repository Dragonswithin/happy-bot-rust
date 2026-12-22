//! `app_commands` and `run_app_command` through assistant turns, against a
//! mock application that publishes closed menus in the accessibility tree and
//! KDE and GTK actions on the private bus (`desktop.rs` harness). Effects are
//! read from the mock's state file.
use super::desktop::{call, failed, ok, start_with};
use super::*;

/// A menu entry; closed menus are not showing.
fn entry(id: &str, role: &str, label: &str, states: Value, more: Value) -> Value {
    let mut node = json!({"id":id,"role":role,"name":label,"states":states,"actions":["Press"]});
    for (key, value) in more.as_object().unwrap() {
        node[key] = value.clone();
    }
    node
}
fn publish(state: &mut Value) {
    let ready = json!(["enabled", "sensitive"]);
    let menu = |id: &str, label: &str, items: Value| {
        entry(
            id,
            "menu item",
            label,
            json!(["enabled", "sensitive"]),
            json!({"children":[
            {"id":format!("{id}-list"),"role":"menu","name":label,"states":[],"children":items}]}),
        )
    };
    let bar = json!({"id":"bar","role":"menu bar","name":"","states":["enabled"],"children":[
        menu("m-file", "File", json!([
            entry("m-new", "menu item", "New", ready.clone(), json!({})),
            entry("m-line", "separator", "", ready.clone(), json!({})),
            menu("m-export", "Export", json!([
                entry("m-pdf", "menu item", "PDF…", ready.clone(), json!({}))])),
            entry("m-print", "menu item", "Print…", json!([]), json!({}))])),
        menu("m-view", "View", json!([
            entry("m-wrap", "check menu item", "Word Wrap", json!(["enabled","sensitive","checkable"]),
                json!({"on_press":[{"kind":"toggle"}]})),
            entry("m-wipe", "menu item", "Delete Everything", ready, json!({}))]))]});
    let frame = &mut state["atspi"][0]["children"][0];
    assert_eq!(frame["id"], "kw-frame");
    frame["children"].as_array_mut().unwrap().push(bar);
    state["app_actions"] = json!({
        "/kwrite/MainWindow_1":{"iface":"org.kde.KMainWindow","actions":{
            "file_new":{"tip":"Create a document","enabled":true},
            "tools_sort":{"tip":"Sort lines","enabled":true},
            "tools_never":{"tip":"Opens a dialog","enabled":true,"never":true}}},
        "/org/example/App":{"iface":"org.gtk.Actions","actions":{
            "zoom":{"enabled":true,"takes":"s"},"dark":{"enabled":true,"on":false}}}});
}
#[test]
fn an_applications_commands_are_listed_and_run_by_name() {
    let Some((model, d, desk)) = start_with(publish) else {
        return;
    };
    let run = |args: Value, decision| call(&d, &model, "run_app_command", args, decision);
    let list = |args: Value| ok(&call(&d, &model, "app_commands", args, None));
    let calls = || desk.read()["calls"].as_array().cloned().unwrap_or_default();

    let all = list(json!({"window":"kwrite"}));
    let (_, rows) = all.split_once('\n').unwrap();
    assert_eq!(
        rows,
        "File: New | Print… [unavailable]\nFile > Export: PDF…\nView: Word Wrap [off] | Delete Everything\n\
         Other actions: tools_never (Opens a dialog) | tools_sort (Sort lines) | app.dark [off] | app.zoom (needs a value, type s)"
    );
    assert!(all.contains("9 command(s), 8 available now"), "{all}");
    let found = list(json!({"window":"kwrite","search":"export"}));
    assert!(found.ends_with("\nFile > Export: PDF…"), "{found}");

    let done = ok(&run(
        json!({"window":"kwrite","command":"file > export > pdf"}),
        None,
    ));
    assert!(
        done.starts_with(
            "Sent \"File > Export > PDF…\" to \"Untitled — KWrite\". No window opened"
        ),
        "{done}"
    );
    let wrap = ok(&run(json!({"window":"kwrite","command":"Word Wrap"}), None));
    assert!(wrap.ends_with("It is now on."), "{wrap}");
    ok(&run(
        json!({"window":"kwrite","command":"tools_sort"}),
        None,
    ));
    let dark = ok(&run(json!({"window":"kwrite","command":"app.dark"}), None));
    assert!(dark.ends_with("It is now on."), "{dark}");
    ok(&run(
        json!({"window":"kwrite","command":"app.zoom","value":"150%"}),
        None,
    ));
    // An application that answers only when its dialog closes still got it.
    ok(&run(
        json!({"window":"kwrite","command":"tools_never"}),
        None,
    ));
    assert_eq!(
        calls()
            .iter()
            .filter(|c| c.get("press").is_some() || c.get("action").is_some())
            .cloned()
            .collect::<Vec<_>>(),
        [
            json!({"press":"m-pdf"}),
            json!({"press":"m-wrap"}),
            json!({"action":"tools_sort","value":[]}),
            json!({"action":"dark","value":[]}),
            json!({"action":"zoom","value":["150%"]}),
            json!({"action":"tools_never","value":[]}),
        ]
    );

    let before = calls().len();
    for (args, why) in [
        (
            json!({"window":"kwrite","command":"Print"}),
            "is not available",
        ),
        (
            json!({"window":"kwrite","command":"Paint"}),
            "no command is named 'Paint'",
        ),
        (
            json!({"window":"kwrite","command":"app.zoom"}),
            "needs a value of type 's'",
        ),
        (
            json!({"window":"kwrite","command":"New","value":1}),
            "takes no value",
        ),
        (
            json!({"window":"kate","command":"New"}),
            "does not publish its commands",
        ),
    ] {
        let text = failed(&run(args, None));
        assert!(text.contains(why), "{text}");
    }
    // A destructive command waits for the user, however it is named.
    failed(&run(
        json!({"window":"kwrite","command":"View > Delete Everything"}),
        Some("deny"),
    ));
    assert_eq!(calls().len(), before);
}
