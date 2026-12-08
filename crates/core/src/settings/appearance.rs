//! Validate the saved panel layout, mascot controls and normalized web shortcuts.
use super::{Checked, fields, object, text, valid};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn sites(values: &mut Value) -> Checked<BTreeSet<String>> {
    let list = values
        .as_array_mut()
        .ok_or("expected a list of website addresses")?;
    let mut seen = BTreeSet::new();
    let mut sites = Vec::new();
    let error = "'ui': invalid web site preferences: expected an http or https website address";
    for v in list.iter() {
        let raw = text(v);
        valid(
            !raw.chars().any(|c| c.is_ascii_control() || c == '\\'),
            error,
        )?;
        let url = url::Url::parse(raw).map_err(|_| error)?;
        valid(
            matches!(url.scheme(), "http" | "https")
                && url.username().is_empty()
                && url.password().is_none(),
            error,
        )?;
        let host = url.host_str().ok_or(error)?.trim_end_matches('.');
        let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
        let key = if host.matches('.').count() > 1 {
            host.strip_prefix("www.").unwrap_or(host)
        } else {
            host
        };
        if seen.insert(format!("{key}{port}")) {
            sites.push(json!(format!("{}://{host}{port}/", url.scheme())))
        }
    }
    *list = sites;
    Ok(seen)
}
pub(super) fn validate(ui: &mut Value, schema: &Value) -> Checked<()> {
    let themes = schema["styles"].as_array().unwrap();
    for (event, sound) in object(&ui["event_sounds"])? {
        valid(
            themes.contains(&sound["theme"]) || sound["theme"] == "wand",
            format!("'ui': sound '{event}' needs an enabled switch and a known sound theme"),
        )?;
    }
    let buttons = schema["start_buttons"].as_array().unwrap();
    let mut seen = BTreeSet::new();
    valid(
        ui["start_screen"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| buttons.contains(v) && seen.insert(text(v))),
        "'ui': invalid start screen buttons",
    )?;
    let grid = ui["start_grid"].as_array().unwrap();
    valid(
        grid.len() == 2
            && grid
                .iter()
                .all(|n| n.as_i64().is_some_and(|v| (1..=4).contains(&v))),
        "'ui': 'start_grid' must be [columns, rows], each 1-4",
    )?;
    let cols = grid[0].as_i64().unwrap();
    let rows = grid[1].as_i64().unwrap();
    for (key, place) in object(&ui["start_screen_places"])? {
        let coords: Vec<_> = place
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_i64)
            .collect();
        let allowed = key == "field" || buttons.iter().any(|b| b == key);
        valid(
            allowed
                && place.as_array().is_some_and(|a| a.len() == 4)
                && matches!(coords.as_slice(),[x,y,w,h] if (1..=cols).contains(w)&&(1..=rows).contains(h)&&(0..=cols-w).contains(x)&&(0..=rows+1-h).contains(y)&&(key!="field"||*h==1)),
            "invalid Home grid placement",
        )?;
    }
    let imports = ui["imported"].as_array_mut().unwrap();
    valid(
        imports
            .iter()
            .all(|v| matches!(v.as_str(), Some("app" | "panel"))),
        "'ui': 'imported' may only list panel, app",
    )?;
    imports.sort_by(|a, b| text(a).cmp(text(b)));
    imports.dedup();
    let pinned = sites(&mut ui["web_pins"])?;
    let hidden = sites(&mut ui["web_hidden"])?;
    valid(
        pinned.is_disjoint(&hidden),
        "'ui': a site cannot be both pinned and hidden",
    )?;
    for (name, r) in fields(&mut ui["sensor_rules"])? {
        valid(!name.is_empty() && r.is_object(), "Invalid sensor setting")?;
        if name.starts_with("smart:") {
            valid(
                object(r)?.len() == 2
                    && r["enabled"].is_boolean()
                    && r["error_step"].as_u64().is_some_and(|n| n > 0),
                "Choose a positive whole number of new SMART errors",
            )?;
            continue;
        }
        if let Some(note) = r.get("note") {
            valid(
                note.as_str()
                    .is_some_and(|s| s.chars().count() <= 160 && !s.chars().any(|c| c < ' ')),
                "Use a single line of up to 160 characters for the sensor note",
            )?
        }
        let custom = r["mode"] == "custom";
        valid(
            (custom || matches!(text(&r["mode"]), "ignore" | "recommended"))
                && object(r)?.keys().all(|k| {
                    matches!(k.as_str(), "mode" | "note")
                        || custom && matches!(k.as_str(), "low" | "high" | "critical" | "offset")
                }),
            "Choose a valid sensor alert mode",
        )?;
        let mut prev = -1e12;
        for k in ["low", "high", "critical", "offset"] {
            if !r[k].is_null() {
                let n = r[k]
                    .as_f64()
                    .filter(|v| (-1e12..=1e12).contains(v))
                    .ok_or("Enter a finite number for each sensor adjustment")?;
                valid(
                    k == "offset" || n >= prev,
                    "The high limit must be at least the low limit, and critical must be at least high",
                )?;
                prev = n;
            }
        }
    }
    Ok(())
}
