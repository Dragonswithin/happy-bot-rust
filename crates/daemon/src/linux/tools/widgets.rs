//! Widget tools: list, add, configure and remove Plasma widgets on the
//! desktop and the panels, through the same shell scripting interface as the
//! panel tools (`panels::evaluate`).
//!
//! `list_widgets` asks the running shell which widget types it can add
//! (`knownWidgetTypes`, labelled with each packaged widget's `metadata.json`
//! name) and what each desktop and panel holds. `add_widget` resolves a plugin
//! id or word, adds it, reads it back and records `widget_added` in the undo
//! journal so the change can be removed again. `configure_widget` writes
//! `Group/key` settings and reads them back, sets a weather widget's station or
//! opens its settings window. `remove_widget` reads back that it went.
//! Scripts embed only JSON-encoded checked values and integer ids.
//!
//! The Weather Report widget's station is chosen by `weather.rs`.
use super::super::{Session, api::Result, undo};
use super::windows::{failure, text};
use super::{panels::evaluate, weather};
use happy_bot_platform as platform;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::LazyLock};

pub(super) const NAMES: &[&str] = &[
    "list_widgets",
    "add_widget",
    "configure_widget",
    "remove_widget",
];
pub(super) const WEATHER: &str = "org.kde.plasma.weather";
static SETTING_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_ .-]*(/[A-Za-z0-9][A-Za-z0-9_ .-]*)*$").unwrap()
});
const STATE: &str = r#"
function describe(c, where) {
    return {id: c.id, screen: c.screen, location: where || c.location,
            widgets: c.widgets().map(function (w) { return {id: w.id, type: w.type}; })};
}
var desktopsNow = desktopsForActivity(currentActivity()).map(function (d) { return describe(d, "desktop"); });
print(JSON.stringify({known: knownWidgetTypes, desktops: desktopsNow, panels: panels().map(function (p) { return describe(p); })}));
"#;

async fn json_of(script: &str) -> Result<Value> {
    let answer = evaluate(script).await?;
    serde_json::from_str(if answer.is_empty() { "null" } else { &answer }).map_err(|_| {
        failure(format!(
            "the Plasma shell's answer could not be read: {}",
            answer.chars().take(200).collect::<String>()
        ))
    })
}
async fn state() -> Result<Value> {
    let found = json_of(STATE).await?;
    if !found.is_object() {
        return Err(failure("the Plasma shell did not describe its widgets"));
    }
    Ok(found)
}
/// Readable names of packaged widgets (`metadata.json` `KPlugin.Name`), by plugin id.
fn names() -> BTreeMap<String, String> {
    let mut roots = vec![platform::data_root()];
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let dirs = if dirs.is_empty() {
        "/usr/local/share:/usr/share".into()
    } else {
        dirs
    };
    roots.extend(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    let mut out = BTreeMap::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root.join("plasma/plasmoids")) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(bytes) = std::fs::read(entry.path().join("metadata.json")) else {
                continue;
            };
            let Ok(meta) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            if let Some(name) = meta["KPlugin"]["Name"].as_str() {
                out.entry(entry.file_name().to_string_lossy().into_owned())
                    .or_insert_with(|| name.to_owned());
            }
        }
    }
    out
}
fn label(plugin: &str, names: &BTreeMap<String, String>) -> String {
    names
        .get(plugin)
        .map_or_else(|| plugin.to_owned(), |n| format!("{n} ({plugin})"))
}
fn known(now: &Value) -> Vec<String> {
    now["known"]
        .as_array()
        .into_iter()
        .flatten()
        .map(text)
        .collect()
}
/// The plugin id meant by `wanted`: exact, else the one whose id or name contains it.
fn resolve(wanted: &str, known: &[String], names: &BTreeMap<String, String>) -> Result<String> {
    let wanted = wanted.trim();
    if known.iter().any(|k| k == wanted) {
        return Ok(wanted.into());
    }
    let word = wanted.to_lowercase().replace(' ', "");
    let exact: Vec<&String> = known
        .iter()
        .filter(|p| p.to_lowercase().rsplit('.').next() == Some(word.as_str()))
        .collect();
    let found = if exact.is_empty() {
        known
            .iter()
            .filter(|p| {
                !word.is_empty()
                    && (p.to_lowercase().contains(&word)
                        || names
                            .get(*p)
                            .is_some_and(|n| n.to_lowercase().replace(' ', "").contains(&word)))
            })
            .collect()
    } else {
        exact
    };
    match found.as_slice() {
        [one] => Ok((*one).clone()),
        [] => Err(failure(format!(
            "Plasma has no widget matching '{wanted}'; list_widgets shows the ones it can add"
        ))),
        many => Err(failure(format!(
            "several widgets match '{wanted}': {}. Give the exact id.",
            many.iter()
                .take(12)
                .map(|p| label(p, names))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}
fn containers(now: &Value) -> Vec<Value> {
    ["desktops", "panels"]
        .iter()
        .flat_map(|k| now[*k].as_array().cloned().unwrap_or_default())
        .collect()
}
fn find(now: &Value, id: &Value) -> Result<(Value, Value)> {
    for c in containers(now) {
        for w in c["widgets"].as_array().into_iter().flatten() {
            if text(&w["id"]) == text(id) && !text(id).is_empty() {
                return Ok((c.clone(), w.clone()));
            }
        }
    }
    Err(failure(format!(
        "there is no widget {}; list_widgets shows them",
        text(id)
    )))
}
fn place(c: &Value) -> String {
    if c["location"] == "desktop" {
        format!("the desktop of screen {}", text(&c["screen"]))
    } else {
        format!("panel {} ({} edge)", text(&c["id"]), text(&c["location"]))
    }
}
fn script_widget(id: i64) -> String {
    format!(
        "var w = null; desktopsForActivity(currentActivity()).concat(panels()).forEach(function (c) {{ c.widgets().forEach(function (x) {{ if (x.id == {id}) w = x; }}); }});"
    )
}
fn split(name: &str) -> (Value, String) {
    let mut parts: Vec<&str> = name.split('/').collect();
    let key = parts.pop().unwrap_or_default().to_owned();
    let groups = if parts.is_empty() {
        json!(["General"])
    } else {
        json!(parts)
    };
    (groups, key)
}
pub(super) async fn write_settings(id: i64, settings: &Map<String, Value>) -> Result<()> {
    let writes: Vec<String> = settings
        .iter()
        .map(|(name, v)| {
            let (groups, key) = split(name);
            format!(
                "w.currentConfigGroup = {groups}; w.writeConfig({}, {v});",
                json!(key)
            )
        })
        .collect();
    evaluate(&format!(
        "{} if (w) {{ {} w.reloadConfig(); print('ok'); }}",
        script_widget(id),
        writes.join(" ")
    ))
    .await?;
    Ok(())
}
pub(super) async fn read_settings(id: i64, names: &[&String]) -> Result<Value> {
    let reads: Vec<String> = names
        .iter()
        .map(|name| {
            let (groups, key) = split(name);
            format!(
                "w.currentConfigGroup = {groups}; out[{}] = w.readConfig({});",
                json!(name),
                json!(key)
            )
        })
        .collect();
    let found = json_of(&format!(
        "{} var out = {{}}; if (w) {{ {} }} print(JSON.stringify(out));",
        script_widget(id),
        reads.join(" ")
    ))
    .await?;
    Ok(if found.is_object() { found } else { json!({}) })
}
pub(super) async fn open_settings(id: i64) -> Result<()> {
    evaluate(&format!(
        "{} if (w) w.showConfigurationInterface();",
        script_widget(id)
    ))
    .await
    .map(|_| ())
}
fn checked(v: &Value) -> Result<Map<String, Value>> {
    match v {
        Value::Null => Ok(Map::new()),
        Value::Object(m) => {
            for (name, item) in m {
                if !SETTING_NAME.is_match(name)
                    || !(item.is_string() || item.is_number() || item.is_boolean())
                {
                    return Err(failure(format!(
                        "invalid setting '{name}': names are \"Group/key\", values text, numbers or true/false"
                    )));
                }
            }
            Ok(m.clone())
        }
        _ => Err(failure(
            "settings must be an object of \"Group/key\": value",
        )),
    }
}
async fn add_widget(a: &Value, local_only: bool) -> Result<String> {
    let (now, names) = (state().await?, names());
    let plugin = resolve(&text(&a["widget"]), &known(&now), &names)?;
    let container = if !text(&a["panel"]).is_empty() {
        let target = now["panels"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| text(&p["id"]) == text(&a["panel"]))
            .ok_or_else(|| {
                failure(format!(
                    "there is no panel {}; list_panels shows them",
                    text(&a["panel"])
                ))
            })?;
        format!(
            "panels().filter(function (p) {{ return p.id == {}; }})[0]",
            target["id"].as_i64().unwrap_or(-1)
        )
    } else {
        let screen = match &a["screen"] {
            Value::Null => 0,
            v => v
                .as_i64()
                .filter(|s| *s >= 0 && !v.is_f64())
                .ok_or_else(|| failure("screen must be a screen number (0 is the first)"))?,
        };
        if !now["desktops"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|d| d["screen"] == screen)
        {
            return Err(failure(format!("there is no desktop on screen {screen}")));
        }
        format!("desktopForScreen({screen})")
    };
    let added = json_of(&format!(
        "var c = {container}; var w = c.addWidget({}); print(JSON.stringify(w ? w.id : null));",
        json!(plugin)
    ))
    .await?;
    let Some(id) = added.as_i64() else {
        return Err(failure(format!("Plasma did not add {plugin}")));
    };
    let (holder, _) = find(&state().await?, &added)?;
    let _ = undo::record(
        "widget_added",
        &format!("Added the {plugin} widget to {}", place(&holder)),
        json!({"id": id}),
    );
    let mut result = format!(
        "Added {} to {} (widget id {id}).",
        label(&plugin, &names),
        place(&holder)
    );
    let settings = checked(&a["settings"])?;
    if !settings.is_empty() {
        write_settings(id, &settings).await?;
    }
    let town = text(&a["place"]).trim().to_owned();
    if plugin == WEATHER {
        result += " ";
        result += &if town.is_empty() {
            "No place was given; ask the user which town, then use configure_widget with place."
                .into()
        } else {
            weather::place(id, &town, local_only).await?
        };
    }
    Ok(result)
}
async fn configure_widget(a: &Value, local_only: bool) -> Result<String> {
    let (container, widget) = find(&state().await?, &a["id"])?;
    let id = widget["id"].as_i64().unwrap_or(-1);
    let settings = checked(&a["settings"])?;
    let mut done = vec![];
    if !settings.is_empty() {
        write_settings(id, &settings).await?;
        let keys: Vec<&String> = settings.keys().collect();
        let after = read_settings(id, &keys).await?;
        let missed: Vec<&str> = settings
            .iter()
            .filter(|(name, v)| {
                let got = python(&after[name.as_str()]);
                got != python(v).to_lowercase() && got != python(v)
            })
            .map(|(n, _)| n.as_str())
            .collect();
        if !missed.is_empty() {
            return Err(failure(format!(
                "Plasma did not keep: {}",
                missed.join(", ")
            )));
        }
        done.push(format!(
            "Set {}.",
            settings
                .iter()
                .map(|(n, v)| format!("{n} = {}", python(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let town = text(&a["place"]).trim().to_owned();
    if !town.is_empty() {
        if widget["type"] != WEATHER {
            return Err(failure(
                "place is only for the weather widget (org.kde.plasma.weather)",
            ));
        }
        done.push(weather::place(id, &town, local_only).await?);
    }
    if a["open_settings"] == true && !done.iter().any(|d| d.contains("settings are open")) {
        open_settings(id).await?;
        done.push("Its settings window is open for the user.".into());
    }
    if done.is_empty() {
        return Err(failure(
            "say what to change: settings, place (weather) or open_settings",
        ));
    }
    Ok(format!(
        "{} on {}: {}",
        text(&widget["type"]),
        place(&container),
        done.join(" ")
    ))
}
/// Python's `str()` of a JSON value, so read-back compares like the reference.
fn python(v: &Value) -> String {
    match v {
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        other => text(other),
    }
}
pub(super) async fn remove_widget(a: &Value) -> Result<String> {
    let (container, widget) = find(&state().await?, &a["id"])?;
    evaluate(&format!(
        "{} if (w) w.remove();",
        script_widget(widget["id"].as_i64().unwrap_or(-1))
    ))
    .await?;
    if find(&state().await?, &widget["id"]).is_err() {
        return Ok(format!(
            "Removed {} from {}.",
            text(&widget["type"]),
            place(&container)
        ));
    }
    Err(failure("Plasma did not remove the widget"))
}
pub(super) async fn run(s: &Session, name: &str, a: &Value) -> Result<String> {
    let local_only = s.settings().value.agent.local_only;
    match name {
        "list_widgets" => {
            let (now, names) = (state().await?, names());
            let word = text(&a["filter"]).trim().to_lowercase();
            let mut known: Vec<String> = known(&now)
                .into_iter()
                .filter(|p| {
                    word.is_empty()
                        || p.to_lowercase().contains(&word)
                        || names
                            .get(p)
                            .is_some_and(|n| n.to_lowercase().contains(&word))
                })
                .collect();
            known.sort();
            let mut lines: Vec<String> = containers(&now)
                .iter()
                .map(|c| {
                    let shown = c["widgets"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|w| format!("{} (id {})", text(&w["type"]), text(&w["id"])))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "On {}: {}",
                        place(c),
                        if shown.is_empty() {
                            "nothing".into()
                        } else {
                            shown
                        }
                    )
                })
                .collect();
            lines.push(format!(
                "Plasma can add {} widget{}{}: {}",
                known.len(),
                if known.len() == 1 { "" } else { "s" },
                if word.is_empty() {
                    String::new()
                } else {
                    format!(" matching '{word}'")
                },
                known
                    .iter()
                    .map(|p| label(p, &names))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            Ok(lines.join("\n"))
        }
        "add_widget" => add_widget(a, local_only).await,
        "configure_widget" => configure_widget(a, local_only).await,
        _ => remove_widget(a).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_and_parses_like_the_reference() {
        let known = vec![
            "org.kde.plasma.analogclock".to_owned(),
            "org.kde.plasma.digitalclock".to_owned(),
            "org.kde.plasma.weather".to_owned(),
        ];
        let names = BTreeMap::from([(
            "org.kde.plasma.analogclock".to_owned(),
            "Analog Clock".to_owned(),
        )]);
        assert_eq!(
            resolve("Analog Clock", &known, &names).unwrap(),
            "org.kde.plasma.analogclock"
        );
        assert_eq!(resolve("weather", &known, &names).unwrap(), WEATHER);
        assert!(resolve("clock", &known, &names).is_err());
        assert!(checked(&json!({"General/../x": 1})).is_err());
        assert_eq!(
            split("WeatherStation/provider"),
            (json!(["WeatherStation"]), "provider".into())
        );
    }
}
