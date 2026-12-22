//! Displays through KScreen's `kscreen-doctor`, ported from Happy Bot KDE
//! `tools/system.py`.
//!
//! The configuration is read from `kscreen-doctor -j`. `configure_displays`
//! refuses a request that would leave no display on. `set_display_mode`
//! changes one display's scale, a mode the display offers or its rotation.
//! Both re-read the configuration afterwards and fail when the displays do
//! not show the requested state. A mode change records the previous scale,
//! mode and rotation as undo kind `display_mode`, which `restore` applies
//! again without journalling the reversal.
use super::{Fault, Result, Value, checked, optional};
use crate::session::undo;
use serde_json::json;

pub(super) const NAMES: &[&str] = &["list_displays", "configure_displays", "set_display_mode"];
/// kscreen-doctor's rotation numbers.
const ROTATIONS: &[(&str, i64)] = &[("normal", 1), ("left", 2), ("inverted", 4), ("right", 8)];
const SCALE: (f64, f64) = (0.5, 3.0);

async fn outputs() -> Result<Vec<Value>> {
    let text = checked("kscreen-doctor", &["-j"], 20).await?;
    serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| v["outputs"].as_array().cloned())
        .ok_or_else(|| Fault::failed("Could not read the display configuration."))
}
fn connected(all: &[Value]) -> Vec<&Value> {
    all.iter().filter(|o| o["connected"] == true).collect()
}
fn name(o: &Value) -> &str {
    o["name"].as_str().unwrap_or_default()
}
/// Python's `format(value, ".{digits}g")` for ordinary magnitudes.
pub(super) fn general(value: f64, digits: usize) -> String {
    if value == 0. || !value.is_finite() {
        return "0".into();
    }
    let magnitude = value.abs().log10().floor() as i32;
    let decimals = (digits as i32 - 1 - magnitude).max(0) as usize;
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').into()
    } else {
        text
    }
}
fn current_mode(o: &Value) -> Option<&Value> {
    o["modes"]
        .as_array()?
        .iter()
        .find(|m| id(&m["id"]) == id(&o["currentModeId"]))
}
fn id(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_owned)
}
fn list(all: &[Value]) -> String {
    let lines: Vec<String> = connected(all)
        .into_iter()
        .map(|o| {
            let size = &o["size"];
            let dim = |k: &str| size[k].as_i64().map_or("?".into(), |v| v.to_string());
            let refresh = current_mode(o)
                .and_then(|m| m["refreshRate"].as_f64())
                .filter(|r| *r != 0.)
                .map(|r| format!(", {} Hz", general(r, 4)))
                .unwrap_or_default();
            format!(
                "{}: {}, {}x{}{refresh}, scale {}{}",
                name(o),
                if o["enabled"] == true { "on" } else { "off" },
                dim("width"),
                dim("height"),
                if o["scale"].is_null() {
                    "1".into()
                } else {
                    o["scale"].to_string()
                },
                if o["priority"] == 1 { ", primary" } else { "" }
            )
        })
        .collect();
    if lines.is_empty() {
        "No displays are connected.".into()
    } else {
        lines.join("\n")
    }
}
fn names(args: &Value, key: &str) -> Result<Vec<String>> {
    match &args[key] {
        Value::Null => Ok(vec![]),
        Value::Array(a) => a
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<_>>()
            .ok_or_else(usage),
        _ => Err(usage()),
    }
}
fn usage() -> Fault {
    Fault::invalid("Give 'enable' and/or 'disable' as lists of display names from list_displays.")
}
async fn configure(args: &Value) -> Result<String> {
    let (enable, disable) = (names(args, "enable")?, names(args, "disable")?);
    if enable.is_empty() && disable.is_empty() {
        return Err(usage());
    }
    let all = outputs().await?;
    let present: Vec<(String, bool)> = connected(&all)
        .into_iter()
        .map(|o| (name(o).to_owned(), o["enabled"] == true))
        .collect();
    if let Some(unknown) = enable
        .iter()
        .chain(&disable)
        .find(|n| !present.iter().any(|(p, _)| p == *n))
    {
        return Err(Fault::invalid(format!(
            "Unknown display '{unknown}'. Connected: {}",
            present
                .iter()
                .map(|(n, _)| n.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    let after: Vec<(String, bool)> = present
        .iter()
        .map(|(n, on)| {
            (
                n.clone(),
                enable.contains(n) || (*on && !disable.contains(n)),
            )
        })
        .collect();
    if !after.iter().any(|(_, on)| *on) {
        return Err(Fault::invalid(
            "That would turn every display off; at least one must stay on.",
        ));
    }
    let mut steps: Vec<String> = enable
        .iter()
        .map(|n| format!("output.{n}.enable"))
        .collect();
    steps.extend(
        disable
            .iter()
            .filter(|n| !enable.contains(n))
            .map(|n| format!("output.{n}.disable")),
    );
    let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
    checked("kscreen-doctor", &steps, 30).await?;
    let now = outputs().await?;
    for (n, on) in &after {
        let state = now
            .iter()
            .find(|o| name(o) == n)
            .map(|o| o["enabled"] == true);
        if state != Some(*on) {
            return Err(Fault::failed(format!(
                "kscreen-doctor answered, but {n} is still {}.",
                if *on { "off" } else { "on" }
            )));
        }
    }
    Ok(format!(
        "Displays now: {}",
        after
            .iter()
            .map(|(n, on)| format!("{n} {}", if *on { "on" } else { "off" }))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

fn mode_text(m: &Value) -> String {
    let size = &m["size"];
    format!(
        "{}x{}@{}",
        size["width"],
        size["height"],
        m["refreshRate"].as_f64().unwrap_or_default().round() as i64
    )
}
fn display<'a>(all: &'a [Value], wanted: &str) -> Result<&'a Value> {
    let outs = connected(all);
    outs.iter()
        .find(|o| name(o) == wanted || (wanted.is_empty() && outs.len() == 1))
        .copied()
        .ok_or_else(|| {
            Fault::invalid(format!(
                "Say which display: {}",
                outs.iter().map(|o| name(o)).collect::<Vec<_>>().join(", ")
            ))
        })
}
/// `{display, scale, mode, rotation}` as the reference journals it.
fn snapshot(o: &Value) -> Value {
    let rotation = ROTATIONS
        .iter()
        .find(|(_, n)| o["rotation"].as_i64() == Some(*n))
        .map_or("normal", |(w, _)| w);
    json!({"display":name(o),"scale":o["scale"].as_f64().unwrap_or(1.),
        "mode":current_mode(o).map(mode_text).unwrap_or_default(),"rotation":rotation})
}
fn summary(s: &Value) -> String {
    format!(
        "{}, scale {}, {}",
        s["mode"].as_str().unwrap_or_default(),
        general(s["scale"].as_f64().unwrap_or(1.), 6),
        s["rotation"].as_str().unwrap_or_default()
    )
}
fn plan(output: &Value, before: &Value, args: &Value) -> Result<Vec<String>> {
    let n = name(output);
    let mut steps = vec![];
    match &args["scale"] {
        Value::Null => (),
        Value::Number(v) if v.as_f64().is_some_and(|s| (SCALE.0..=SCALE.1).contains(&s)) => {
            let s = (v.as_f64().unwrap() * 100.).round() / 100.;
            steps.push(format!("output.{n}.scale.{}", general(s, 6)))
        }
        _ => {
            return Err(Fault::invalid(format!(
                "Scale is a number from {} to {}, such as 1.25 for 125%.",
                SCALE.0, SCALE.1
            )));
        }
    }
    let resolution = optional(args, "resolution").to_lowercase().replace(' ', "");
    let refresh = &args["refresh_rate"];
    if !resolution.is_empty() || !refresh.is_null() {
        let refresh = match refresh {
            Value::Null => None,
            Value::Number(r) => r.as_f64(),
            _ => return Err(Fault::invalid("'refresh_rate' must be a number of Hz.")),
        };
        let size = if resolution.is_empty() {
            before["mode"]
                .as_str()
                .unwrap_or_default()
                .split('@')
                .next()
                .unwrap_or_default()
                .to_owned()
        } else {
            resolution
        };
        let modes: Vec<&Value> = output["modes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| mode_text(m).split('@').next() == Some(size.as_str()))
            .filter(|m| {
                refresh
                    .is_none_or(|r| (m["refreshRate"].as_f64().unwrap_or_default() - r).abs() < 1.)
            })
            .collect();
        let Some(best) = modes.iter().max_by(|a, b| {
            a["refreshRate"]
                .as_f64()
                .unwrap_or_default()
                .total_cmp(&b["refreshRate"].as_f64().unwrap_or_default())
        }) else {
            let mut offered: Vec<String> = output["modes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(mode_text)
                .collect();
            offered.sort();
            offered.dedup();
            return Err(Fault::invalid(format!(
                "{n} has no mode {size}{}. It offers: {}",
                refresh
                    .map(|r| format!("@{}", general(r, 12)))
                    .unwrap_or_default(),
                offered.join(", ")
            )));
        };
        steps.push(format!("output.{n}.mode.{}", id(&best["id"])))
    }
    match args["rotation"].as_str() {
        None if args["rotation"].is_null() => (),
        Some(r) if ROTATIONS.iter().any(|(w, _)| *w == r) => {
            steps.push(format!("output.{n}.rotation.{r}"))
        }
        _ => {
            return Err(Fault::invalid(
                "Rotation is one of normal, left, inverted, right.",
            ));
        }
    }
    if steps.is_empty() {
        return Err(Fault::invalid(
            "Say what to change: scale, resolution, refresh_rate or rotation.",
        ));
    }
    Ok(steps)
}
async fn set_mode(args: &Value, record: bool) -> Result<String> {
    let all = outputs().await?;
    let output = display(&all, optional(args, "display"))?;
    let n = name(output).to_owned();
    let before = snapshot(output);
    let steps = plan(output, &before, args)?;
    let refs: Vec<&str> = steps.iter().map(String::as_str).collect();
    checked("kscreen-doctor", &refs, 30).await?;
    let fresh = outputs().await?;
    let after = snapshot(display(&fresh, &n)?);
    let wanted_scale = args["scale"].as_f64().map(|s| (s * 100.).round() / 100.);
    let scale_ok =
        wanted_scale.is_none_or(|s| (after["scale"].as_f64().unwrap_or_default() - s).abs() < 0.01);
    let rotation_ok = args["rotation"].is_null() || after["rotation"] == args["rotation"];
    let mode_step = steps
        .iter()
        .find_map(|s| s.strip_prefix(&format!("output.{n}.mode.")));
    let mode_ok = mode_step.is_none_or(|m| {
        fresh
            .iter()
            .find(|o| name(o) == n)
            .is_some_and(|o| id(&o["currentModeId"]) == m)
    });
    if !(scale_ok && rotation_ok && mode_ok) {
        return Err(Fault::failed(format!(
            "kscreen-doctor answered, but display {n} reads {}.",
            summary(&after)
        )));
    }
    let mut note = "";
    if record
        && undo::record(
            "display_mode",
            &format!("Changed display {n} from {}", summary(&before)),
            before.clone(),
        )
        .is_err()
    {
        note = " Undo could not be saved."
    }
    Ok(format!(
        "Display {n} is now {}, scale {}, rotation {} (was {}).{note}",
        after["mode"].as_str().unwrap_or_default(),
        general(after["scale"].as_f64().unwrap_or(1.), 6),
        after["rotation"].as_str().unwrap_or_default(),
        summary(&before)
    ))
}

pub(super) async fn run(name: &str, args: &Value) -> Result<String> {
    match name {
        "list_displays" => Ok(list(&outputs().await?)),
        "configure_displays" => configure(args).await,
        _ => set_mode(args, true).await,
    }
}
pub(super) async fn restore(data: &Value) -> Result<String> {
    let mode = data["mode"].as_str().unwrap_or_default();
    let (size, refresh) = mode.split_once('@').unwrap_or((mode, ""));
    let mut args =
        json!({"display":data["display"],"scale":data["scale"],"rotation":data["rotation"]});
    if !size.is_empty()
        && let Ok(r) = refresh.parse::<f64>()
    {
        args["resolution"] = size.into();
        args["refresh_rate"] = r.into();
    }
    set_mode(&args, false).await
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Vec<Value> {
        serde_json::from_value(json!([
            {"name":"eDP-1","connected":true,"enabled":true,"priority":1,"scale":1.25,"rotation":1,
             "size":{"width":2560,"height":1600},"currentModeId":"2",
             "modes":[{"id":"1","refreshRate":59.94,"size":{"width":2560,"height":1600}},
                      {"id":"2","refreshRate":143.98,"size":{"width":2560,"height":1600}},
                      {"id":"3","refreshRate":60.0,"size":{"width":1920,"height":1200}}]},
            {"name":"HDMI-A-1","connected":true,"enabled":false,"scale":1,"size":{},"modes":[]},
            {"name":"DP-2","connected":false}
        ]))
        .unwrap()
    }
    #[test]
    fn listing_and_mode_plans() {
        let all = sample();
        assert_eq!(
            list(&all),
            "eDP-1: on, 2560x1600, 144 Hz, scale 1.25, primary\nHDMI-A-1: off, ?x?, scale 1"
        );
        assert_eq!(general(59.94, 4), "59.94");
        assert_eq!(general(1.0, 6), "1");
        let out = display(&all, "eDP-1").unwrap();
        let before = snapshot(out);
        assert_eq!(summary(&before), "2560x1600@144, scale 1.25, normal");
        let steps = plan(
            out,
            &before,
            &json!({"refresh_rate":60,"scale":1.5,"rotation":"left"}),
        )
        .unwrap();
        assert_eq!(
            steps,
            [
                "output.eDP-1.scale.1.5",
                "output.eDP-1.mode.1",
                "output.eDP-1.rotation.left"
            ]
        );
        assert_eq!(
            plan(out, &before, &json!({"resolution":"1920 x 1200"})).unwrap(),
            ["output.eDP-1.mode.3"]
        );
        let e = plan(out, &before, &json!({"resolution":"800x600"})).unwrap_err();
        assert!(
            e.message
                .contains("It offers: 1920x1200@60, 2560x1600@144, 2560x1600@60")
        );
        assert!(plan(out, &before, &json!({"scale":4})).is_err());
        assert!(plan(out, &before, &json!({})).is_err());
        assert!(display(&all, "").is_err());
    }
}
