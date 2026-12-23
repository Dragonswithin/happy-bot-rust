//! Windows of a Plasma desktop, for the window tools.
//!
//! KWin scripts (`kwin::run`) are the only interface KWin offers for this on
//! Wayland. `scripts` has the snippets. KWin applies geometry after a script
//! returns, so placement replies report the requested geometry, as the reference
//! does; the contract tests read the mock compositor's state back independently.
//! Without KWin every call fails with KWin's `unavailable` fault. The text that a
//! window shows is read from its accessibility tree.
use super::{Act, Result, Value, failure, json, text};
use crate::session::{atspi, kwin};

#[path = "scripts.rs"]
mod scripts;
use scripts::{
    ARRANGE_JS, FIND_JS, GEOMETRY_JS, LIST_INSPECTABLE_JS, LIST_WINDOWS_JS, STATE_JS, UNDO_JS,
};

pub(in crate::session::tools) const FOCUSED_WINDOW_HINT: &str = "This is the focused window. If the user named a different window or dialog, pass that name to ui_snapshot to read it without switching focus.";
pub(super) const LISTED_HINT: &str = "\nTo read a window's displayed message or progress, use ui_snapshot with its id when available.";
/// What `set_window_state` sets.
pub(super) const STATES: &[&str] = &["minimized", "fullscreen", "keep_above", "desktop"];

/// Run a snippet with the window-description helpers in scope.
async fn script(body: &str) -> Result<Value> {
    kwin::run(&format!("{}{body}", kwin::WINDOW_FIELDS_JS)).await
}
/// Every ordinary window KWin lists, described. `dialogs` adds those.
pub(in crate::session::tools) async fn all(dialogs: bool) -> Result<Vec<Value>> {
    Ok(script(if dialogs {
        LIST_INSPECTABLE_JS
    } else {
        LIST_WINDOWS_JS
    })
    .await?
    .as_array()
    .cloned()
    .unwrap_or_default())
}
/// The window the user is working in, or null.
pub(super) async fn current() -> Result<Value> {
    kwin::current_window().await.map_err(|e| failure(e.message))
}
/// Returns `{window}`, or `{matched, candidates}` unless exactly one matches, or
/// `{error, screens}`.
pub(super) async fn act(args: Value, act: Act) -> Result<Value> {
    let action = match act {
        Act::Look => "return { window: describe(w) };",
        Act::Focus => {
            "w.minimized = false; workspace.activeWindow = w; return { window: describe(w) };"
        }
        Act::Close => "var info = describe(w); w.closeWindow(); return { window: info };",
        Act::Arrange => ARRANGE_JS,
        Act::Move => GEOMETRY_JS,
        Act::Change => STATE_JS,
        Act::Undo => UNDO_JS,
    };
    kwin::run(&format!(
        "{}{}var args = {args};\n{FIND_JS}{action}",
        kwin::WINDOW_FIELDS_JS,
        kwin::CURRENT_WINDOW_JS
    ))
    .await
}
/// What `Act::Undo` needs to bring back a window that is as `now` describes it.
pub(super) async fn origin(now: &Value) -> Option<Value> {
    let mut data = json!({"window": now["id"]});
    for name in ["x", "y", "width", "height", "minimized", "fullscreen"] {
        data[name] = now[name].clone();
    }
    Some(data)
}
pub(super) async fn still_open(id: &str) -> bool {
    let script = format!(
        "var id = {};\nreturn workspace.windowList().some(function (w) {{ return !w.deleted && String(w.internalId) === id; }});",
        json!(id)
    );
    kwin::run(&script).await.map_or(true, |v| v == true)
}
/// Every window, dialogs included, belonging to process `pid`; empty when KWin is unreachable.
pub(in crate::session::tools) async fn windows_of_process(pid: i64) -> Vec<Value> {
    script(&format!("return workspace.windowList().filter(function (w) {{ return w.pid === {pid} && !w.deleted; }}).map(describe);"))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

pub(in crate::session::tools) async fn show_desktop(show: bool) -> Result<()> {
    script(&format!("workspace.showingDesktop = {show}; return true;")).await?;
    Ok(())
}
/// Ask every window to close whose application and title have none of `keep`, in
/// small letters. Returns the ones that were asked.
pub(in crate::session::tools) async fn close_others(keep: &[String]) -> Result<Vec<String>> {
    let closed = script(&format!(
        "var keep = {}; var closed = [];workspace.windowList().forEach(function (w) {{  if (!w.normalWindow) {{ return; }}  var name = (w.resourceClass + ' ' + w.caption).toLowerCase();  for (var i = 0; i < keep.length; i++) {{ if (name.indexOf(keep[i]) >= 0) {{ return; }} }}  closed.push(w.resourceClass + ': ' + w.caption); w.closeWindow();}}); return closed;",
        json!(keep)
    ))
    .await?;
    Ok(closed.as_array().into_iter().flatten().map(text).collect())
}
/// The text with `wanted` in it that a window shows, if its application tells.
pub(in crate::session::tools) async fn shown_text(window: &Value, wanted: &str) -> Option<String> {
    let (pid, title) = (window["pid"].as_i64().unwrap_or(-1), text(&window["title"]));
    let snap = atspi::take_snapshot(pid, &title, "", false).await.ok()?;
    let hit = snap.elements.iter().find(|e| {
        format!("{} {}", e.name, e.value)
            .to_lowercase()
            .contains(wanted)
    })?;
    let shown = if hit.value.is_empty() {
        &hit.name
    } else {
        &hit.value
    };
    Some(shown.chars().take(80).collect())
}
