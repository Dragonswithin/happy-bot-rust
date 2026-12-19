//! Run short JavaScript snippets inside KWin and return their JSON result.
//!
//! KWin exposes window state and window management to its scripts, not to
//! plain D-Bus queries. `run` wraps a snippet so its return value (or the
//! exception it throws) is JSON-encoded and sent back with `callDBus` to this
//! daemon's unique name on the shared session connection (`bus::session`),
//! tagged with a one-time token. The bridge object is exported once at
//! `BRIDGE_PATH`. The snippet is written to a private file in the runtime
//! directory, loaded under a one-time plugin name through
//! `org.kde.kwin.Scripting.loadScript` and started with `org.kde.kwin.Script.run`.
//! After the reply or the timeout, the script is unloaded and the file removed.
//!
//! Calls are serialized by an async lock so window operations stay ordered.
//! `run` awaits up to its timeout and never blocks a runtime thread. Without
//! KWin (other desktops, no session bus) every call fails with an
//! `unavailable` fault, so callers report the capability as missing instead of
//! failing the whole request. A snippet that throws yields a `failed` fault.
//! The token is random, so another session client cannot forge a reply it
//! has not seen.
use super::{
    api::{Fault, Result},
    bus, platform, store,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Write, os::unix::fs::OpenOptionsExt, sync::Mutex};
use tokio::sync::{Mutex as Serial, OnceCell, oneshot};

const BRIDGE_PATH: &str = "/io/github/dragonswithin/HappyBot/KWinBridge";
const BRIDGE_INTERFACE: &str = "io.github.dragonswithin.HappyBot.KWinBridge";
const DEFAULT_SECONDS: f64 = 5.0;

static WAITERS: Mutex<BTreeMap<String, oneshot::Sender<String>>> = Mutex::new(BTreeMap::new());
static EXPORTED: OnceCell<()> = OnceCell::const_new();
static CALLS: Serial<()> = Serial::const_new(());

struct Bridge;
#[zbus::interface(name = "io.github.dragonswithin.HappyBot.KWinBridge")]
impl Bridge {
    #[zbus(name = "Result")]
    fn result(&self, token: String, payload: String) {
        if let Some(waiter) = WAITERS.lock().ok().and_then(|mut w| w.remove(&token)) {
            let _ = waiter.send(payload);
        }
    }
}

fn unavailable(message: impl Into<String>) -> Fault {
    Fault::new("unavailable", message)
}
fn wrapper(body: &str, bus: &str, token: &str) -> String {
    format!(
        r#"(function () {{
    var payload;
    try {{
        var value = (function () {{
{body}
        }})();
        payload = JSON.stringify({{ ok: true, value: value === undefined ? null : value }});
    }} catch (error) {{
        payload = JSON.stringify({{ ok: false, error: String(error) }});
    }}
    callDBus("{bus}", "{BRIDGE_PATH}", "{BRIDGE_INTERFACE}", "Result", "{token}", payload);
}})();
"#
    )
}

/// Run `body` (statements ending in `return <JSON value>;`) inside KWin.
pub(super) async fn run(body: &str) -> Result<Value> {
    run_for(body, DEFAULT_SECONDS).await
}
pub(super) async fn run_for(body: &str, seconds: f64) -> Result<Value> {
    let connection = bus::session().await?;
    EXPORTED
        .get_or_try_init(|| async {
            connection
                .object_server()
                .at(BRIDGE_PATH, Bridge)
                .await
                .map(|_| ())
        })
        .await
        .map_err(|_| unavailable("Happy Bot could not listen for KWin's answer."))?;
    let unique = connection
        .unique_name()
        .map(|n| n.to_string())
        .ok_or_else(|| unavailable("There is no desktop session bus."))?;
    let token = store::random_id()?[..24].to_owned();
    let plugin = format!("happybot_{token}");
    let root = platform::runtime_root();
    store::mkdir(&root).map_err(|_| store::storage())?;
    let file = root.join(format!("kwin-{token}.js"));
    let _serial = CALLS.lock().await;
    let (tx, rx) = oneshot::channel();
    WAITERS
        .lock()
        .map_err(|_| store::storage())?
        .insert(token.clone(), tx);
    let outcome = async {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .and_then(|mut f| f.write_all(wrapper(body, &unique, &token).as_bytes()))
            .map_err(|_| store::storage())?;
        let scripting = bus::proxy("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting").await?;
        let id: i32 = scripting
            .call(
                "loadScript",
                &(file.to_string_lossy().as_ref(), plugin.as_str()),
            )
            .await
            .map_err(|_| unavailable("KWin scripting is not available in this desktop session."))?;
        if id < 0 {
            return Err(unavailable("KWin refused to load the script."));
        }
        let script = bus::proxy(
            "org.kde.KWin",
            &format!("/Scripting/Script{id}"),
            "org.kde.kwin.Script",
        )
        .await?;
        script
            .call::<_, _, ()>("run", &())
            .await
            .map_err(|_| unavailable("KWin did not run the script."))?;
        tokio::time::timeout(std::time::Duration::from_secs_f64(seconds), rx)
            .await
            .map_err(|_| unavailable(format!("KWin did not answer within {seconds}s.")))?
            .map_err(|_| unavailable("KWin did not answer."))
    }
    .await;
    if let Ok(mut waiters) = WAITERS.lock() {
        waiters.remove(&token);
    }
    if let Ok(scripting) = bus::proxy("org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting").await
    {
        let _ = scripting
            .call::<_, _, bool>("unloadScript", &(plugin.as_str(),))
            .await;
    }
    let _ = std::fs::remove_file(&file);
    let reply: Value = serde_json::from_str(&outcome?)
        .map_err(|_| Fault::failed("KWin returned an unreadable answer."))?;
    if reply["ok"] != true {
        return Err(Fault::failed(format!(
            "The KWin script failed: {}",
            reply["error"].as_str().unwrap_or("unknown error")
        )));
    }
    Ok(reply["value"].clone())
}

/// Describes a window as plain JSON data shared by every window snippet.
pub(super) const WINDOW_FIELDS_JS: &str = r#"
function describe(w) {
    var g = w.frameGeometry;
    return {
        id: String(w.internalId), title: w.caption, app: w.resourceClass, pid: w.pid,
        x: Math.round(g.x), y: Math.round(g.y), width: Math.round(g.width), height: Math.round(g.height),
        minimized: w.minimized, fullscreen: w.fullScreen, active: w === workspace.activeWindow,
        screen: w.output ? w.output.name : "", desktop: w.desktops.length ? w.desktops[0].name : "all"
    };
}
"#;
/// The window the user is working in. While they type in the panel the active
/// window is the panel, so this falls back to the topmost ordinary window on
/// the current desktop. Happy Bot's and Plasma's own windows never count.
pub(super) const CURRENT_WINDOW_JS: &str = r#"
function isUserWindow(w) {
    var own = ["plasmawindowed", "plasmashell", "org.kde.plasmashell", "happy-bot-ui", "io.github.dragonswithin.happybot.rust"];
    return (w.normalWindow || w.dialog) && own.indexOf(String(w.resourceClass)) < 0;
}
function currentWindow() {
    var active = workspace.activeWindow;
    if (active && isUserWindow(active)) { return active; }
    var stack = workspace.stackingOrder;
    for (var i = stack.length - 1; i >= 0; i--) {
        var w = stack[i];
        if (isUserWindow(w) && !w.minimized && (w.onAllDesktops || w.desktops.indexOf(workspace.currentDesktop) >= 0)) {
            return w;
        }
    }
    return null;
}
"#;
/// Finds the one window `args.window` names: an ID (braces optional), an
/// exact application, or text in the application or title; `current` or ""
/// for the window the user is in.
const FIND_JS: &str = r#"
function selectable(w) { return !w.deleted && (w.normalWindow || (args.inspect && w.dialog)); }
function find(query) {
    var all = workspace.windowList().filter(selectable);
    var bare = String(query).replace(/[{}]/g, "").toLowerCase();
    var byId = all.filter(function (w) { return String(w.internalId).replace(/[{}]/g, "").toLowerCase() === bare; });
    if (byId.length) { return byId; }
    var text = String(query).toLowerCase();
    var exactApp = all.filter(function (w) { return String(w.resourceClass).toLowerCase() === text; });
    if (exactApp.length === 1) { return exactApp; }
    return all.filter(function (w) {
        return String(w.resourceClass).toLowerCase().indexOf(text) >= 0
            || String(w.caption).toLowerCase().indexOf(text) >= 0;
    });
}
function findAny(query) {
    var bare = String(query).replace(/[{}]/g, "").toLowerCase();
    var byId = workspace.windowList().filter(function (w) {
        return !w.deleted && String(w.internalId).replace(/[{}]/g, "").toLowerCase() === bare;
    });
    return byId.length ? byId : find(query);
}
var found = (args.window === "" || args.window === "current")
    ? (currentWindow() ? [currentWindow()] : []) : findAny(args.window);
if (found.length !== 1) { return { matched: found.length }; }
var w = found[0];
"#;

/// The window the user is working in, or `Null` when none is focused.
pub(super) async fn current_window() -> Result<Value> {
    run(&format!(
        "{WINDOW_FIELDS_JS}{CURRENT_WINDOW_JS}var current = currentWindow();\nreturn current ? describe(current) : null;"
    ))
    .await
}
async fn on_window(window: &str, action: &str) -> Result<Value> {
    let args = json!({"window": window.trim(), "inspect": false});
    let result = run(&format!(
        "{WINDOW_FIELDS_JS}{CURRENT_WINDOW_JS}var args = {args};\n{FIND_JS}{action}"
    ))
    .await?;
    match result["matched"].as_u64() {
        Some(0) => Err(Fault::missing(format!("No window matches '{window}'."))),
        Some(n) => Err(Fault::invalid(format!("{n} windows match '{window}'."))),
        None => Ok(result["window"].clone()),
    }
}
/// KWin's description (ID, title, app, PID, geometry, active) of one window.
pub(super) async fn describe_window(window: &str) -> Result<Value> {
    on_window(window, "return { window: describe(w) };").await
}
/// Unminimize and activate one window.
pub(super) async fn focus_window(window: &str) -> Result<Value> {
    on_window(
        window,
        "w.minimized = false; workspace.activeWindow = w; return { window: describe(w) };",
    )
    .await
}
/// The internal ID of the active window, or "" when KWin cannot say.
pub(super) async fn active_window_id() -> String {
    run("return { id: workspace.activeWindow ? String(workspace.activeWindow.internalId) : '' };")
        .await
        .ok()
        .and_then(|v| v["id"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapper_reports_value_and_errors_to_the_token() {
        let source = wrapper("return 1;", ":1.42", "abc");
        assert!(
            source.contains("callDBus(\":1.42\", \"/io/github/dragonswithin/HappyBot/KWinBridge\"")
        );
        assert!(source.contains("\"Result\", \"abc\", payload"));
        assert!(source.contains("ok: false, error: String(error)"));
    }
}
