//! Tools for all windows at once: Show Desktop, closing the others, saved window
//! layouts and finding the window that shows some text.
//!
//! `windows` lists the windows and acts on them, on every system. Saved layouts
//! live in the settings' `layouts` map and are written through `Profile::change`,
//! which validates names and geometry; restoring moves each matching open window
//! and names applications that are not running. `find_window_with_text` checks
//! titles, then what up to `MAX_SEARCHED_WINDOWS` windows show, as far as their
//! applications tell it (`windows::shown_text`).
use super::super::{
    Session,
    api::{Fault, Result},
};
use super::windows::{self, Act, failure, text};
use serde_json::{Value, json};

pub(super) const NAMES: &[&str] = &[
    "show_desktop",
    "close_other_windows",
    "save_layout",
    "restore_layout",
    "list_layouts",
    "delete_layout",
    "find_window_with_text",
];
const MAX_SEARCHED_WINDOWS: usize = 15;

async fn show_desktop(a: &Value) -> Result<String> {
    let show = match &a["show"] {
        Value::Null => true,
        Value::Bool(b) => *b,
        _ => return Err(failure("'show' must be true or false")),
    };
    windows::show_desktop(show).await?;
    Ok(if show {
        "Showing the desktop."
    } else {
        "Windows are back."
    }
    .into())
}
async fn close_other_windows(a: &Value) -> Result<String> {
    let keep: Vec<String> = a["keep"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| text(v).to_lowercase())
        .filter(|s| !s.trim().is_empty())
        .collect();
    let closed = windows::close_others(&keep).await?;
    if closed.is_empty() {
        return Ok("No other windows were open.".into());
    }
    Ok(format!(
        "Asked {} windows to close (any with unsaved work will ask first):\n{}",
        closed.len(),
        closed.join("\n")
    ))
}
fn layout_name(a: &Value) -> String {
    a["name"].as_str().unwrap_or("").trim().to_owned()
}
async fn save_layout(s: &Session, a: &Value) -> Result<String> {
    let name = layout_name(a);
    let open = windows::all(false).await?;
    let apps: Vec<String> = a["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| text(v).to_lowercase())
        .collect();
    let entry: Vec<Value> = open
        .iter()
        .filter(|w| apps.is_empty() || apps.iter().any(|app| text(&w["app"]).to_lowercase().contains(app)))
        .map(|w| json!({"app": w["app"], "x": w["x"], "y": w["y"], "width": w["width"], "height": w["height"]}))
        .collect();
    if entry.is_empty() {
        return Err(failure("no matching windows are open to save"));
    }
    let names = entry
        .iter()
        .map(|w| text(&w["app"]))
        .collect::<Vec<_>>()
        .join(", ");
    let count = entry.len();
    let key = name.clone();
    s.profile()
        .change(move |doc| {
            if !doc["layouts"].is_object() {
                doc["layouts"] = json!({});
            }
            doc["layouts"][key] = Value::Array(entry);
            Ok(())
        })
        .map_err(|e| failure(e.message))?;
    Ok(format!(
        "Saved the layout '{name}' with {count} windows: {names}"
    ))
}
async fn restore_layout(s: &Session, a: &Value) -> Result<String> {
    let name = layout_name(a);
    let settings = s.settings();
    let layouts = &settings.value.layouts;
    let Some(wanted) = layouts.get(&name) else {
        let saved = layouts.keys().cloned().collect::<Vec<_>>().join(", ");
        return Err(failure(format!(
            "there is no layout '{name}'. Saved: {}",
            if saved.is_empty() {
                "none".into()
            } else {
                saved
            }
        )));
    };
    let open = windows::all(false).await?;
    let (mut placed, mut missing, mut used) = (vec![], vec![], vec![]);
    for w in wanted {
        let Some(found) = open
            .iter()
            .find(|o| text(&o["app"]) == w.app && !used.contains(&o["id"]))
        else {
            missing.push(w.app.clone());
            continue;
        };
        used.push(found["id"].clone());
        windows::on_window(
            json!({"window": found["id"], "x": w.x, "y": w.y, "width": w.width, "height": w.height}),
            Act::Move,
            false,
        )
        .await?;
        placed.push(w.app.clone());
    }
    let mut out = format!(
        "Placed {} windows ({}).",
        placed.len(),
        if placed.is_empty() {
            "none".into()
        } else {
            placed.join(", ")
        }
    );
    if !missing.is_empty() {
        out += &format!(
            " Not running, so not placed: {}. Start them and restore again.",
            missing.join(", ")
        );
    }
    Ok(out)
}
fn list_layouts(s: &Session) -> String {
    let settings = s.settings();
    let lines: Vec<String> = settings
        .value
        .layouts
        .iter()
        .map(|(name, w)| {
            format!(
                "{name}: {}",
                w.iter()
                    .map(|w| w.app.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
        .collect();
    if lines.is_empty() {
        "No layouts are saved.".into()
    } else {
        lines.join("\n")
    }
}
fn delete_layout(s: &Session, a: &Value) -> Result<String> {
    let name = layout_name(a);
    if !s.settings().value.layouts.contains_key(&name) {
        return Err(failure(format!("there is no layout '{name}'")));
    }
    let key = name.clone();
    s.profile()
        .change(move |doc| {
            if let Some(map) = doc["layouts"].as_object_mut() {
                map.remove(&key);
            }
            Ok(())
        })
        .map_err(|e| failure(e.message))?;
    Ok(format!("Deleted the layout '{name}'."))
}
async fn find_window_with_text(a: &Value) -> Result<String> {
    let wanted = a["text"]
        .as_str()
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if wanted.chars().count() < 2 {
        return Err(failure(
            "'text' is required: words that appear in the window",
        ));
    }
    let mut found = vec![];
    for w in windows::all(false).await?.iter().take(MAX_SEARCHED_WINDOWS) {
        let (id, app, title) = (text(&w["id"]), text(&w["app"]), text(&w["title"]));
        if format!("{title} {app}").to_lowercase().contains(&wanted) {
            found.push(format!("id {id}  {app}  \"{title}\"  (in its title)"));
            continue;
        }
        if let Some(shown) = windows::shown_text(w, &wanted).await {
            found.push(format!("id {id}  {app}  \"{title}\"  (shows: {shown})"));
        }
    }
    Ok(if found.is_empty() {
        format!("No open window shows '{wanted}'.")
    } else {
        found.join("\n")
    })
}
pub(super) async fn run(s: &Session, name: &str, a: &Value) -> Result<String> {
    match name {
        "show_desktop" => show_desktop(a).await,
        "close_other_windows" => close_other_windows(a).await,
        "save_layout" => save_layout(s, a).await,
        "restore_layout" => restore_layout(s, a).await,
        "list_layouts" => Ok(list_layouts(s)),
        "delete_layout" => delete_layout(s, a),
        "find_window_with_text" => find_window_with_text(a).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}
