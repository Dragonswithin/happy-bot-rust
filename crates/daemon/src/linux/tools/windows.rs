//! Window tools: list, describe, focus, close, place, resize and change the
//! state of application windows through KWin scripts (`kwin::run`), the only
//! interface KWin offers for this on Wayland.
//!
//! Windows are addressed by the `window` argument: a KWin internal id (braces
//! optional), text matched case-insensitively against the application and
//! title, or `current` (the default) for the window the user is working in.
//! Text must match exactly one window. None or several fail with a candidate
//! list carrying ids, so a stale or vague reference never acts on a guess.
//! Inspection (`inspect`) also reaches dialogs and prefers an exact title.
//!
//! KWin applies geometry after a script returns, so placement replies report
//! the requested geometry, as the reference does; the contract tests read
//! the mock compositor's state back independently. Before a window is placed,
//! resized or changed in state its current place is written to the undo
//! journal (`undo::record("window", ...)`), and `undo_window` puts it back.
//! `close_window` asks the window to close and polls KWin for up to
//! `CLOSE_WAIT` before reporting whether it went or is still open behind a
//! prompt. Without KWin every call fails with KWin's `unavailable` fault.
use super::super::{
    api::{Fault, Result},
    kwin, undo,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub(super) use super::window_scripts::GEOMETRY_JS;
use super::window_scripts::{
    ARRANGE_JS, FIND_JS, LIST_INSPECTABLE_JS, LIST_WINDOWS_JS, STATE_JS, UNDO_JS,
};

pub(super) const LAYOUTS: &[&str] = &[
    "left",
    "right",
    "top",
    "bottom",
    "top-left",
    "top-right",
    "bottom-left",
    "bottom-right",
    "maximize",
    "center",
    "restore",
];
pub(super) const FOCUSED_WINDOW_HINT: &str = "This is the focused window. If the user named a different window or dialog, pass that name to ui_snapshot to read it without switching focus.";
const CLOSE_WAIT: Duration = Duration::from_secs(3);
const CLOSE_POLL: Duration = Duration::from_millis(200);

pub(super) const NAMES: &[&str] = &[
    "active_window",
    "list_windows",
    "focus_window",
    "close_window",
    "arrange_window",
    "move_resize_window",
    "set_window_state",
];

pub(super) fn describe(w: &Value) -> String {
    format!(
        "id {}  {}  \"{}\"  {}x{} at {},{} on {}",
        text(&w["id"]),
        text(&w["app"]),
        text(&w["title"]),
        w["width"],
        w["height"],
        w["x"],
        w["y"],
        text(&w["screen"])
    )
}
pub(super) fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}
pub(super) fn failure(msg: impl Into<String>) -> Fault {
    Fault::failed(msg)
}
/// Run a snippet with the window-description helpers in scope.
pub(super) async fn script(body: &str) -> Result<Value> {
    kwin::run(&format!("{}{body}", kwin::WINDOW_FIELDS_JS)).await
}
/// Every ordinary window KWin lists, described.
pub(super) async fn list() -> Result<Vec<Value>> {
    Ok(script(LIST_WINDOWS_JS)
        .await?
        .as_array()
        .cloned()
        .unwrap_or_default())
}
/// Find the one window `arguments.window` names and run `action` on it.
pub(super) async fn on_window(arguments: Value, action: &str, inspect: bool) -> Result<Value> {
    let target = arguments["window"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("current")
        .to_owned();
    let mut payload = arguments;
    payload["window"] = json!(target);
    payload["inspect"] = json!(inspect);
    let result = kwin::run(&format!(
        "{}{}var args = {payload};\n{FIND_JS}{action}",
        kwin::WINDOW_FIELDS_JS,
        kwin::CURRENT_WINDOW_JS
    ))
    .await?;
    if let Some(matched) = result["matched"].as_u64() {
        if inspect && matched == 0 {
            return Err(failure(format!(
                "no window matches '{target}'. Check the window title."
            )));
        }
        let listing = result["candidates"]
            .as_array()
            .into_iter()
            .flatten()
            .map(describe)
            .collect::<Vec<_>>()
            .join("\n");
        let listing = if listing.is_empty() {
            "(no windows are open)".into()
        } else {
            listing
        };
        let problem = if matched == 0 {
            "no window matches".into()
        } else {
            format!("{matched} windows match")
        };
        return Err(failure(if inspect {
            format!(
                "{problem} '{target}'. Ask which window to read, using its full title or id:\n{listing}"
            )
        } else {
            format!("{problem} '{target}'. Use an id from this list:\n{listing}")
        }));
    }
    if let Some(error) = result["error"].as_str().filter(|e| !e.is_empty()) {
        let screens = result["screens"]
            .as_array()
            .map(|s| s.iter().map(text).collect::<Vec<_>>().join(", "))
            .filter(|s| !s.is_empty())
            .map(|s| format!(" Screens: {s}."))
            .unwrap_or_default();
        return Err(failure(format!("{error}{screens}")));
    }
    Ok(result)
}
/// KWin's description of the one window `window` names.
pub(super) async fn describe_window(window: &str, inspect: bool) -> Result<Value> {
    Ok(on_window(
        json!({"window": window}),
        "return { window: describe(w) };",
        inspect,
    )
    .await?["window"]
        .clone())
}
/// Every window, dialogs included, belonging to process `pid`; empty when KWin is unreachable.
pub(super) async fn windows_of_process(pid: i64) -> Vec<Value> {
    script(&format!("return workspace.windowList().filter(function (w) {{ return w.pid === {pid} && !w.deleted; }}).map(describe);"))
        .await
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}
pub(super) async fn focus(window: &str) -> Result<String> {
    let result = on_window(
        json!({"window": window}),
        "w.minimized = false; workspace.activeWindow = w; return { window: describe(w) };",
        false,
    )
    .await?;
    Ok(format!("Focused: {}", describe(&result["window"])))
}
fn optional_int(a: &Value, name: &str) -> Result<Value> {
    match &a[name] {
        Value::Null => Ok(Value::Null),
        Value::Number(n) => Ok(json!(
            n.as_i64()
                .unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64)
        )),
        _ => Err(failure(format!("'{name}' must be a number"))),
    }
}
fn optional_bool(a: &Value, name: &str) -> Result<Value> {
    match &a[name] {
        v @ (Value::Null | Value::Bool(_)) => Ok(v.clone()),
        _ => Err(failure(format!("'{name}' must be true or false"))),
    }
}
async fn remember_place(a: &Value, verb: &str) {
    let Ok(before) = describe_window(a["window"].as_str().unwrap_or("current"), false).await else {
        return;
    };
    let mut data = json!({"window": before["id"]});
    for name in ["x", "y", "width", "height", "minimized", "fullscreen"] {
        data[name] = before[name].clone();
    }
    let _ = undo::record(
        "window",
        &format!(
            "{verb} window {} \"{}\"",
            text(&before["app"]),
            text(&before["title"])
        ),
        data,
    );
}
async fn still_open(id: &str) -> bool {
    let script = format!(
        "var id = {};\nreturn workspace.windowList().some(function (w) {{ return !w.deleted && String(w.internalId) === id; }});",
        json!(id)
    );
    kwin::run(&script).await.map_or(true, |v| v == true)
}
async fn close(a: &Value) -> Result<String> {
    let window = on_window(
        json!({"window": a["window"]}),
        "var info = describe(w); w.closeWindow(); return { window: info };",
        false,
    )
    .await?["window"]
        .clone();
    let id = text(&window["id"]);
    let deadline = Instant::now() + CLOSE_WAIT;
    while still_open(&id).await {
        if Instant::now() >= deadline {
            let prompts = windows_of_process(window["pid"].as_i64().unwrap_or(-1))
                .await
                .iter()
                .filter(|w| w["id"] != window["id"])
                .map(describe)
                .collect::<Vec<_>>();
            let shown = if prompts.is_empty() {
                String::new()
            } else {
                format!("\nIt is showing:\n{}", prompts.join("\n"))
            };
            return Ok(format!(
                "Still open after asking it to close; the application may be asking about unsaved work: {}{shown}",
                describe(&window)
            ));
        }
        tokio::time::sleep(CLOSE_POLL).await;
    }
    Ok(format!("Closed: {}", describe(&window)))
}
async fn list_windows() -> Result<String> {
    let all = script(LIST_INSPECTABLE_JS).await?;
    let lines = all
        .as_array()
        .into_iter()
        .flatten()
        .map(|w| {
            let flags = ["active", "minimized", "fullscreen"]
                .into_iter()
                .filter(|f| w[*f] == true)
                .collect::<Vec<_>>();
            format!(
                "{}  desktop {}{}",
                describe(w),
                text(&w["desktop"]),
                if flags.is_empty() {
                    String::new()
                } else {
                    format!("  [{}]", flags.join(", "))
                }
            )
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return Ok("(no application windows are open)".into());
    }
    Ok(format!(
        "{}\nTo read a window's displayed message or progress, use ui_snapshot with its id when available.",
        lines.join("\n")
    ))
}
async fn active_window() -> Result<String> {
    let window = kwin::current_window()
        .await
        .map_err(|e| failure(e.message))?;
    let Some(fields) = window.as_object() else {
        return Err(failure("no window is focused"));
    };
    // The reference prints KWin's fields in its own order, skipping empty ones.
    let mut lines = [
        "id",
        "title",
        "app",
        "pid",
        "x",
        "y",
        "width",
        "height",
        "minimized",
        "fullscreen",
        "active",
        "screen",
        "desktop",
    ]
    .iter()
    .filter_map(|k| fields.get(*k).map(|v| (k, v)))
    .filter(|(_, v)| !matches!(v, Value::Null | Value::Bool(false)) && **v != json!(""))
    .map(|(k, v)| format!("{k}: {}", python_value(v)))
    .collect::<Vec<_>>();
    lines.push(FOCUSED_WINDOW_HINT.into());
    Ok(lines.join("\n"))
}
/// How Python's `str()` prints a JSON scalar, for the reference's `key: value` lines.
fn python_value(v: &Value) -> String {
    match v {
        Value::Bool(true) => "True".into(),
        other => text(other),
    }
}
pub(super) async fn run(name: &str, a: &Value) -> Result<String> {
    match name {
        "active_window" => active_window().await,
        "list_windows" => list_windows().await,
        "focus_window" => focus(a["window"].as_str().unwrap_or("current")).await,
        "close_window" => close(a).await,
        "arrange_window" => {
            let layout = a["layout"].as_str().unwrap_or_default();
            if !LAYOUTS.contains(&layout) {
                return Err(failure(format!(
                    "'layout' must be one of: {}",
                    LAYOUTS.join(", ")
                )));
            }
            let screen = a["screen"].as_str().filter(|s| !s.is_empty());
            remember_place(a, "Arranged").await;
            let result = on_window(
                json!({"window": a["window"], "layout": layout, "screen": screen}),
                ARRANGE_JS,
                false,
            )
            .await?;
            Ok(format!("Placed {layout}: {}", describe(&result["window"])))
        }
        "move_resize_window" => {
            let mut geometry = json!({"window": a["window"]});
            for name in ["x", "y", "width", "height"] {
                geometry[name] = optional_int(a, name)?;
            }
            if ["x", "y", "width", "height"]
                .iter()
                .all(|n| geometry[n].is_null())
            {
                return Err(failure("give at least one of x, y, width, height"));
            }
            for name in ["width", "height"] {
                if geometry[name].as_i64().is_some_and(|v| v < 50) {
                    return Err(failure(format!("'{name}' must be at least 50 pixels")));
                }
            }
            remember_place(a, "Moved").await;
            let result = on_window(geometry, GEOMETRY_JS, false).await?;
            Ok(format!("Now: {}", describe(&result["window"])))
        }
        "set_window_state" => {
            let mut state = json!({"window": a["window"]});
            for name in ["minimized", "fullscreen", "keep_above"] {
                state[name] = optional_bool(a, name)?;
            }
            state["desktop"] = optional_int(a, "desktop")?;
            if ["minimized", "fullscreen", "keep_above", "desktop"]
                .iter()
                .all(|n| state[n].is_null())
            {
                return Err(failure(
                    "give at least one of minimized, fullscreen, keep_above, desktop",
                ));
            }
            remember_place(a, "Changed").await;
            let result = on_window(state, STATE_JS, false).await?;
            Ok(format!("Now: {}", describe(&result["window"])))
        }
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}
/// Undo of a recorded window place (`undo::record("window", ...)`).
pub(super) async fn undo_window(data: &Value) -> Result<String> {
    let mut args = json!({"window": data["window"]});
    for name in ["x", "y", "width", "height", "minimized", "fullscreen"] {
        args[name] = data[name].clone();
    }
    let result = on_window(args, UNDO_JS, false).await?;
    Ok(format!(
        "Put the window back: {}",
        describe(&result["window"])
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn descriptions_match_the_reference_format() {
        let w = json!({"id":"{a1}","app":"firefox","title":"Docs","width":800,"height":600,"x":0,"y":40,"screen":"DP-1"});
        assert_eq!(
            describe(&w),
            "id {a1}  firefox  \"Docs\"  800x600 at 0,40 on DP-1"
        );
        assert_eq!(python_value(&json!(true)), "True");
        assert_eq!(python_value(&json!(1234)), "1234");
    }
    #[test]
    fn invalid_numbers_and_flags_are_refused_before_kwin() {
        assert!(optional_int(&json!({"x":"left"}), "x").is_err());
        assert_eq!(optional_int(&json!({"x":12.7}), "x").unwrap(), json!(12));
        assert!(optional_bool(&json!({"minimized":1}), "minimized").is_err());
    }
}
