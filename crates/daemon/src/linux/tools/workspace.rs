//! Workspace tools: virtual desktops, activities, Show Desktop, closing other
//! windows, saved window layouts and finding the window that shows some text.
//!
//! Virtual desktops use KWin's `/VirtualDesktopManager` properties and
//! methods, activities the Activity Manager, both on the session bus through
//! `bus`. Properties are read with explicit `Properties.Get` calls so a change
//! is read back fresh. Show Desktop and closing windows run KWin scripts
//! (`kwin::run` via `windows::script`). Saved layouts live in the settings'
//! `layouts` map and are written through `Profile::change`, which validates
//! names and geometry; restoring moves each matching open window with the
//! window tools' geometry script and names applications that are not running.
//! `find_window_with_text` checks titles, then reads up to
//! `MAX_SEARCHED_WINDOWS` windows' accessibility trees, skipping applications
//! that publish none. Missing services fail with the bus's `unavailable` fault.
use super::super::{
    Session,
    api::{Fault, Result},
    atspi, bus,
};
use super::windows::{self, failure, text};
use serde_json::{Value, json};
use zbus::zvariant::{OwnedValue, Value as Variant};

pub(super) const NAMES: &[&str] = &[
    "list_workspaces",
    "desktop_action",
    "activity_action",
    "show_desktop",
    "close_other_windows",
    "save_layout",
    "restore_layout",
    "list_layouts",
    "delete_layout",
    "find_window_with_text",
];
const DESKTOPS: (&str, &str, &str) = (
    "org.kde.KWin",
    "/VirtualDesktopManager",
    "org.kde.KWin.VirtualDesktopManager",
);
const ACTIVITIES: (&str, &str, &str) = (
    "org.kde.ActivityManager",
    "/ActivityManager/Activities",
    "org.kde.ActivityManager.Activities",
);
const MAX_SEARCHED_WINDOWS: usize = 15;
type Activity = (String, String, String, String, i32);

fn bus_failure(e: zbus::Error) -> Fault {
    failure(match e {
        zbus::Error::MethodError(_, Some(detail), _) => detail,
        other => other.to_string(),
    })
}
async fn get(name: &str) -> Result<OwnedValue> {
    let p = bus::proxy(DESKTOPS.0, DESKTOPS.1, "org.freedesktop.DBus.Properties").await?;
    p.call("Get", &(DESKTOPS.2, name))
        .await
        .map_err(bus_failure)
}
async fn desktops() -> Result<(Vec<(u32, String, String)>, String)> {
    let mut list: Vec<(u32, String, String)> = get("desktops")
        .await?
        .try_into()
        .map_err(|_| failure("KWin described its desktops in an unexpected form"))?;
    list.sort();
    let current: String = get("current").await?.try_into().unwrap_or_default();
    Ok((list, current))
}
async fn desktop_call<B>(method: &str, body: &B) -> Result<()>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let p = bus::proxy(DESKTOPS.0, DESKTOPS.1, DESKTOPS.2).await?;
    p.call_method(method, body).await.map_err(bus_failure)?;
    Ok(())
}
async fn activities() -> Result<(Vec<Activity>, String)> {
    let p = bus::proxy(ACTIVITIES.0, ACTIVITIES.1, ACTIVITIES.2).await?;
    let list: Vec<Activity> = p
        .call("ListActivitiesWithInformation", &())
        .await
        .map_err(bus_failure)?;
    let current: String = p.call("CurrentActivity", &()).await.map_err(bus_failure)?;
    Ok((list, current))
}
async fn list_workspaces() -> Result<String> {
    let (list, current) = desktops().await?;
    let mut lines = vec![format!(
        "Virtual desktops: {}",
        list.iter()
            .enumerate()
            .map(|(i, (_, id, name))| format!(
                "{}. {name}{}",
                i + 1,
                if *id == current { " (current)" } else { "" }
            ))
            .collect::<Vec<_>>()
            .join(", ")
    )];
    if let Ok((items, active)) = activities().await {
        lines.push(format!(
            "Activities: {}",
            items
                .iter()
                .map(|a| format!("{}{}", a.1, if a.0 == active { " (current)" } else { "" }))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(lines.join("\n"))
}
async fn desktop_id(wanted: &Value) -> Result<(String, String)> {
    let (list, _) = desktops().await?;
    let key = text(wanted).trim().to_lowercase();
    for (i, (_, id, name)) in list.iter().enumerate() {
        if key == (i + 1).to_string() || key == name.to_lowercase() {
            return Ok((id.clone(), name.clone()));
        }
    }
    Err(failure(format!(
        "there is no virtual desktop '{}'. {}",
        text(wanted),
        list_workspaces().await?
    )))
}
async fn desktop_action(a: &Value) -> Result<String> {
    let name = a["name"].as_str().unwrap_or("").trim();
    match a["action"].as_str() {
        Some("switch") => {
            let (id, name) = desktop_id(&a["desktop"]).await?;
            let p = bus::proxy(DESKTOPS.0, DESKTOPS.1, "org.freedesktop.DBus.Properties").await?;
            p.call_method("Set", &(DESKTOPS.2, "current", Variant::from(id.as_str())))
                .await
                .map_err(bus_failure)?;
            Ok(format!("Switched to desktop {name}."))
        }
        Some("create") => {
            let name = if name.is_empty() { "Desktop" } else { name };
            let (list, _) = desktops().await?;
            desktop_call("createDesktop", &(list.len() as u32, name)).await?;
            Ok(format!("Created the virtual desktop {name}."))
        }
        Some("rename") => {
            let (id, old) = desktop_id(&a["desktop"]).await?;
            if name.is_empty() {
                return Err(failure("'name' is required"));
            }
            desktop_call("setDesktopName", &(id.as_str(), name)).await?;
            Ok(format!("Renamed desktop {old} to {name}."))
        }
        Some("remove") => {
            let (id, name) = desktop_id(&a["desktop"]).await?;
            if desktops().await?.0.len() < 2 {
                return Err(failure("the last virtual desktop cannot be removed"));
            }
            desktop_call("removeDesktop", &(id.as_str(),)).await?;
            Ok(format!(
                "Removed desktop {name}; its windows moved to another desktop."
            ))
        }
        _ => Err(failure("'action' must be switch, create, rename or remove")),
    }
}
async fn activity_action(a: &Value) -> Result<String> {
    let name = a["name"].as_str().unwrap_or("").trim();
    if name.is_empty() {
        return Err(failure("'name' is required"));
    }
    let (list, _) = activities().await?;
    let p = bus::proxy(ACTIVITIES.0, ACTIVITIES.1, ACTIVITIES.2).await?;
    match a["action"].as_str() {
        Some("create") => {
            p.call_method("AddActivity", &(name,))
                .await
                .map_err(bus_failure)?;
            Ok(format!("Created the activity {name}."))
        }
        Some("switch") => {
            let Some(found) = list
                .iter()
                .find(|i| i.1.to_lowercase() == name.to_lowercase())
            else {
                return Err(failure(format!(
                    "there is no activity '{name}'. {}",
                    list_workspaces().await?
                )));
            };
            p.call_method("SetCurrentActivity", &(found.0.as_str(),))
                .await
                .map_err(bus_failure)?;
            Ok(format!("Switched to the activity {}.", found.1))
        }
        _ => Err(failure("'action' must be switch or create")),
    }
}
async fn close_other_windows(a: &Value) -> Result<String> {
    let keep: Vec<String> = a["keep"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| text(v).to_lowercase())
        .filter(|s| !s.trim().is_empty())
        .collect();
    let closed = windows::script(&format!(
        "var keep = {}; var closed = [];workspace.windowList().forEach(function (w) {{  if (!w.normalWindow) {{ return; }}  var name = (w.resourceClass + ' ' + w.caption).toLowerCase();  for (var i = 0; i < keep.length; i++) {{ if (name.indexOf(keep[i]) >= 0) {{ return; }} }}  closed.push(w.resourceClass + ': ' + w.caption); w.closeWindow();}}); return closed;",
        json!(keep)
    ))
    .await?;
    let closed: Vec<String> = closed.as_array().into_iter().flatten().map(text).collect();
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
    let open = windows::list().await?;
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
    let open = windows::list().await?;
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
            windows::GEOMETRY_JS,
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
    for w in windows::list().await?.iter().take(MAX_SEARCHED_WINDOWS) {
        let (id, app, title) = (text(&w["id"]), text(&w["app"]), text(&w["title"]));
        if format!("{title} {app}").to_lowercase().contains(&wanted) {
            found.push(format!("id {id}  {app}  \"{title}\"  (in its title)"));
            continue;
        }
        let Ok(snap) =
            atspi::take_snapshot(w["pid"].as_i64().unwrap_or(-1), &title, "", false).await
        else {
            continue;
        };
        if let Some(hit) = snap.elements.iter().find(|e| {
            format!("{} {}", e.name, e.value)
                .to_lowercase()
                .contains(&wanted)
        }) {
            let shown: String = (if hit.value.is_empty() {
                &hit.name
            } else {
                &hit.value
            })
            .chars()
            .take(80)
            .collect();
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
        "list_workspaces" => list_workspaces().await,
        "desktop_action" => desktop_action(a).await,
        "activity_action" => activity_action(a).await,
        "show_desktop" => {
            let show = match &a["show"] {
                Value::Null => true,
                Value::Bool(b) => *b,
                _ => return Err(failure("'show' must be true or false")),
            };
            windows::script(&format!("workspace.showingDesktop = {show}; return true;")).await?;
            Ok(if show {
                "Showing the desktop."
            } else {
                "Windows are back."
            }
            .into())
        }
        "close_other_windows" => close_other_windows(a).await,
        "save_layout" => save_layout(s, a).await,
        "restore_layout" => restore_layout(s, a).await,
        "list_layouts" => Ok(list_layouts(s)),
        "delete_layout" => delete_layout(s, a),
        "find_window_with_text" => find_window_with_text(a).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}
