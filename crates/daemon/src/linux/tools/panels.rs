//! Panel tools: list the desktop's Plasma panels and move or restyle one the
//! way Plasma's own panel settings do, through the shell's scripting
//! interface (`org.kde.PlasmaShell.evaluateScript` via `qdbus6`), which
//! applies at once with no restart. Editing the shell's configuration file
//! instead would change nothing on screen and be overwritten.
//!
//! Scripts are built only from checked enum values, booleans and integers,
//! never from the model's text. `change_panel` reads the panel back, polling
//! briefly because Plasma moves a panel to another edge a moment later, and
//! fails when a setting did not take, naming what Plasma shows. `evaluate`
//! is shared with the widget tools; each script is bounded by `TIMEOUT`
//! seconds. Without Plasma (no `qdbus6` or shell) calls fail and say why.
use super::super::{api::Result, process};
use super::windows::{failure, text};
use serde_json::{Value, json};
use std::time::Duration;

pub(super) const NAMES: &[&str] = &["list_panels", "change_panel"];
const TIMEOUT: u64 = 10;
const LOCATIONS: &[&str] = &["top", "bottom", "left", "right"];
const ALIGNMENTS: &[&str] = &["left", "center", "right"];
const HIDING: &[&str] = &["none", "autohide", "dodgewindows", "windowsgobelow"];
const LENGTH_MODES: &[&str] = &["fill", "fit", "custom"];
const HEIGHT_RANGE: (i64, i64) = (16, 200);
const READ: &str = "var out = []; panels().forEach(function (p) { out.push({id: p.id, screen: p.screen, location: p.location, alignment: p.alignment, height: p.height, floating: p.floating, hiding: p.hiding, lengthMode: p.lengthMode, widgets: p.widgets().length}); }); print(JSON.stringify(out));";

/// Run a Plasma shell script and return what it printed.
pub(super) async fn evaluate(script: &str) -> Result<String> {
    if happy_bot_platform::files::program("qdbus6").is_none() {
        return Err(failure(
            "qdbus6 is not installed, so the Plasma shell cannot be reached",
        ));
    }
    let out = process::run(
        process::command("qdbus6")?.args([
            "org.kde.plasmashell",
            "/PlasmaShell",
            "org.kde.PlasmaShell.evaluateScript",
            script,
        ]),
        &[],
        4 * 1024 * 1024,
        TIMEOUT,
    )
    .await
    .map_err(|e| failure(format!("the Plasma shell did not answer: {}", e.message)))?;
    if !out.success {
        let err = String::from_utf8_lossy(if out.stderr.is_empty() {
            &out.stdout
        } else {
            &out.stderr
        });
        return Err(failure(format!(
            "the Plasma shell did not answer: {}",
            err.trim().chars().take(200).collect::<String>()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
pub(super) async fn panels() -> Result<Vec<Value>> {
    let answer = evaluate(READ).await?;
    let found: Value = serde_json::from_str(if answer.is_empty() { "[]" } else { &answer })
        .map_err(|_| failure("the Plasma shell's answer about its panels could not be read"))?;
    Ok(found.as_array().cloned().unwrap_or_default())
}
fn python(v: &Value) -> String {
    match v {
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        other => text(other),
    }
}
pub(super) fn describe(p: &Value) -> String {
    format!(
        "panel {} on screen {}: {} edge, {}-aligned, {} px thick, {}, hiding {}, length {}, {} widgets",
        python(&p["id"]),
        python(&p["screen"]),
        text(&p["location"]),
        text(&p["alignment"]),
        python(&p["height"]),
        if p["floating"] == true {
            "floating"
        } else {
            "not floating"
        },
        text(&p["hiding"]),
        text(&p["lengthMode"]),
        python(&p["widgets"])
    )
}
fn choose(found: &[Value], wanted: &Value) -> Result<Value> {
    let wanted = text(wanted);
    if wanted.is_empty() {
        return match found {
            [one] => Ok(one.clone()),
            _ => Err(failure(
                "there are several panels; give the id of one (list_panels shows them)",
            )),
        };
    }
    found
        .iter()
        .find(|p| python(&p["id"]) == wanted)
        .cloned()
        .ok_or_else(|| {
            failure(format!(
                "there is no panel {wanted}; list_panels shows the panels"
            ))
        })
}
/// Python's `repr` of a JSON scalar, for "x is 'top', not 'left'".
fn repr(v: &Value) -> String {
    match v {
        Value::String(s) => format!("'{s}'"),
        Value::Null => "None".into(),
        other => python(other),
    }
}
async fn change_panel(a: &Value) -> Result<String> {
    let found = panels().await?;
    if found.is_empty() {
        return Err(failure("there are no panels"));
    }
    let panel = choose(&found, &a["panel"])?;
    let mut changes: Vec<(&str, Value)> = vec![];
    for (key, choices) in [
        ("location", LOCATIONS),
        ("alignment", ALIGNMENTS),
        ("hiding", HIDING),
        ("lengthMode", LENGTH_MODES),
    ] {
        if !a[key].is_null() {
            if !a[key].as_str().is_some_and(|v| choices.contains(&v)) {
                return Err(failure(format!(
                    "{key} must be one of {}",
                    choices.join(", ")
                )));
            }
            changes.push((key, a[key].clone()));
        }
    }
    if !a["floating"].is_null() {
        if !a["floating"].is_boolean() {
            return Err(failure("floating must be true or false"));
        }
        changes.push(("floating", a["floating"].clone()));
    }
    if !a["height"].is_null() {
        let h = a["height"]
            .as_i64()
            .filter(|h| (HEIGHT_RANGE.0..=HEIGHT_RANGE.1).contains(h));
        let Some(h) = h.filter(|_| !a["height"].is_f64()) else {
            return Err(failure(format!(
                "height must be a whole number of pixels from {} to {}",
                HEIGHT_RANGE.0, HEIGHT_RANGE.1
            )));
        };
        changes.push(("height", json!(h)));
    }
    if changes.is_empty() {
        return Err(failure(
            "say what to change: location, alignment, height, floating, hiding or lengthMode",
        ));
    }
    let id = panel["id"]
        .as_i64()
        .ok_or_else(|| failure("the panel has no usable id"))?;
    let assignments = changes
        .iter()
        .map(|(k, v)| format!("p.{k} = {v};"))
        .collect::<Vec<_>>()
        .join(" ");
    evaluate(&format!(
        "panels().forEach(function (p) {{ if (p.id == {id}) {{ {assignments} }} }});"
    ))
    .await?;
    let mut after = Value::Null;
    for _ in 0..10 {
        after = choose(&panels().await?, &panel["id"])?;
        if changes.iter().all(|(k, v)| after[*k] == *v) {
            return Ok(format!("Done. Plasma now shows {}.", describe(&after)));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let missed = changes
        .iter()
        .filter(|(k, v)| after[*k] != *v)
        .map(|(k, v)| format!("{k} is {}, not {}", repr(&after[*k]), repr(v)))
        .collect::<Vec<_>>()
        .join(", ");
    Err(failure(format!(
        "Plasma did not apply all of it: {missed}. Now: {}",
        describe(&after)
    )))
}
pub(super) async fn run(name: &str, a: &Value) -> Result<String> {
    match name {
        "list_panels" => {
            let found = panels().await?;
            Ok(if found.is_empty() {
                "There are no panels.".into()
            } else {
                found.iter().map(describe).collect::<Vec<_>>().join("\n")
            })
        }
        _ => change_panel(a).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn descriptions_and_choice_follow_the_reference() {
        let p = json!({"id":1,"screen":0,"location":"top","alignment":"center","height":44,"floating":true,"hiding":"none","lengthMode":"fill","widgets":3});
        assert_eq!(
            describe(&p),
            "panel 1 on screen 0: top edge, center-aligned, 44 px thick, floating, hiding none, length fill, 3 widgets"
        );
        assert!(choose(&[p.clone(), p.clone()], &Value::Null).is_err());
        assert_eq!(
            choose(std::slice::from_ref(&p), &json!("1")).unwrap()["id"],
            1
        );
        assert_eq!(repr(&json!("top")), "'top'");
    }
}
