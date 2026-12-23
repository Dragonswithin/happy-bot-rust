//! Workspace tools: virtual desktops and activities of Plasma.
//!
//! Virtual desktops use KWin's `/VirtualDesktopManager` properties and
//! methods, activities the Activity Manager, both on the session bus through
//! `bus`. Properties are read with explicit `Properties.Get` calls so a change
//! is read back fresh. Missing services fail with the bus's `unavailable` fault.
use super::super::{
    api::{Fault, Result},
    bus,
};
use super::windows::{failure, text};
use serde_json::Value;
use zbus::zvariant::{OwnedValue, Value as Variant};

pub(super) const NAMES: &[&str] = &["list_workspaces", "desktop_action", "activity_action"];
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
pub(super) async fn run(name: &str, a: &Value) -> Result<String> {
    match name {
        "list_workspaces" => list_workspaces().await,
        "desktop_action" => desktop_action(a).await,
        "activity_action" => activity_action(a).await,
        _ => Err(Fault::invalid("That tool is unavailable.")),
    }
}
