//! Which calls to an application need the user's approval.
//!
//! The application can write wherever the user can, and does not say which of
//! its steps replace a file, so this judges the tool's name and its arguments.
//! Ken's choice of 21 December 2026: opening an existing file does not ask,
//! saving over one does. `needed` therefore asks for
//!
//! - any step that names an existing file, except a tool in `OPENS`. A path is
//!   read as the application would: from the home folder, inside a longer
//!   command ("saveas plan.dxf"), or without the extension it will add;
//! - a save that names no file, which writes back to the opened one. That
//!   includes every save sent through a general command, batch or script tool,
//!   whose target cannot be known here;
//! - an explicit request to replace, overwrite or delete.
//!
//! Unclear cases ask. A new file never does. Nothing here is a sandbox: see
//! `tools::sandbox::application` for what the application can reach.
use super::super::platform;
use regex::Regex;
use serde_json::Value;
use std::{path::PathBuf, sync::LazyLock};

/// Tools that only open the file they are given, in the installed Craft apps.
const OPENS: &[&str] = &[
    "doc_open",
    "open",
    "open_document",
    "open_file",
    "open_presentation",
    "open_project",
    "open_session",
    "open_workbook",
];
/// Arguments that name the file a tool writes.
const TARGETS: &[&str] = &["path", "file", "out", "output"];
static SAVES: LazyLock<Regex> = LazyLock::new(|| Regex::new("(?i)save|overwrite").unwrap());
/// Tools that run any command, so their arguments say what happens.
static RUNS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new("(?i)(^|_)(command|commands|run|execute|batch|script|js|action)(_|$)").unwrap()
});

fn location(text: &str) -> PathBuf {
    let text = text.strip_prefix("file://").unwrap_or(text);
    platform::home().join(text.strip_prefix("~/").unwrap_or(text))
}
/// Whether `text` is an existing file or contains the path of one.
fn mentions_file(text: &str) -> bool {
    let file = |part: &str| !part.is_empty() && location(part).is_file();
    file(text.trim())
        || text
            .split(['"', '\'', '`', '\n'])
            .any(|part| file(part.trim()))
        || text
            .split(|c: char| c.is_whitespace() || "\"'`()[]{}<>,;=|".contains(c))
            .any(file)
}
/// Whether `text` names a file that exists once the application adds its extension.
fn completes_to_file(text: &str) -> bool {
    let path = location(text.trim());
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return false;
    };
    let start = format!("{}.", name.to_string_lossy());
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with(&start) && e.path().is_file())
}
fn names_file(value: &Value) -> bool {
    match value {
        Value::String(text) => mentions_file(text),
        Value::Array(list) => list.iter().any(names_file),
        Value::Object(map) => map.iter().any(|(key, v)| {
            names_file(v)
                || TARGETS.contains(&key.as_str()) && v.as_str().is_some_and(completes_to_file)
        }),
        _ => false,
    }
}
/// An explicit request to replace or delete, at any depth.
fn replaces(value: &Value) -> bool {
    match value {
        Value::Array(list) => list.iter().any(replaces),
        Value::Object(map) => map.iter().any(|(key, v)| {
            matches!(key.as_str(), "replace" | "overwrite" | "delete") && *v == true
                || v.as_str()
                    .is_some_and(|v| v.eq_ignore_ascii_case("overwrite"))
                || replaces(v)
        }),
        _ => false,
    }
}
/// Whether a general command's arguments ask for a save anywhere.
fn asks_to_save(value: &Value) -> bool {
    match value {
        Value::String(text) => SAVES.is_match(text),
        Value::Array(list) => list.iter().any(asks_to_save),
        Value::Object(map) => map
            .iter()
            .any(|(key, v)| *v == true && SAVES.is_match(key) || asks_to_save(v)),
        _ => false,
    }
}
/// Whether the tool saves without saying where.
fn saves_in_place(tool: &str, args: &Value) -> bool {
    let named = || {
        TARGETS
            .iter()
            .any(|key| args[*key].as_str().is_some_and(|v| !v.trim().is_empty()))
    };
    SAVES.is_match(tool) && !named() || RUNS.is_match(tool) && asks_to_save(args)
}
/// Whether calling `tool` with `args` needs the user first.
pub(in crate::session) fn needed(tool: &str, args: &Value) -> bool {
    replaces(args) || saves_in_place(tool, args) || !OPENS.contains(&tool) && names_file(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn opening_is_free_and_every_way_to_write_over_a_file_asks() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("My plan.designcraft");
        let plain = folder.path().join("plan.dxf");
        std::fs::write(&file, "x").unwrap();
        std::fs::write(&plain, "x").unwrap();
        let (file, plain) = (file.to_str().unwrap(), plain.to_str().unwrap());
        let new = folder.path().join("new.dxf");
        let new = new.to_str().unwrap();
        let bare = file.strip_suffix(".designcraft").unwrap();
        let up = "../".repeat(platform::home().components().count());
        let relative = format!("{up}{}", plain.trim_start_matches('/'));
        for (tool, args) in [
            ("open_document", json!({"path":file})),
            ("doc_open", json!({"path":relative})),
            ("open_project", json!({"new":true})),
            ("save_document", json!({"path":new})),
            ("export", json!({"path":new,"format":"pdf"})),
            (
                "type_text",
                json!({"text":"Save the date, or overwrite it"}),
            ),
            ("command_line", json!({"text":"line 0,0 10,10"})),
            ("execute", json!({"command":"page.add","params":{}})),
        ] {
            assert!(!needed(tool, &args), "{tool} {args}");
        }
        for (tool, args) in [
            ("save_document", json!({"path":file})),
            ("save_document", json!({"path":bare})),
            ("save_document", json!({"path":relative})),
            ("save_document", json!({"path":format!("~/{relative}")})),
            ("export", json!({"path":format!("file://{plain}")})),
            ("save_document", json!({})),
            ("save_document", json!({"path":" "})),
            ("doc_save", json!({"doc":1,"path":null})),
            ("save_session", json!({"path":new,"replace":true})),
            ("open_document", json!({"path":file,"overwrite":true})),
            ("export", json!({"dir":"/tmp","conflict":"overwrite"})),
            ("execute", json!({"command":"file.save"})),
            (
                "command_run",
                json!({"id":"file.saveAs","params":{"path":new}}),
            ),
            ("batch", json!({"commands":["slide.new", "file.save"]})),
            (
                "command_batch",
                json!({"steps":[{"id":"doc.close","params":{"save":true}}]}),
            ),
            ("command_line", json!({"text":"QSAVE"})),
            ("script", json!({"text":format!("dxfout {plain}\n")})),
            (
                "run_script",
                json!({"code":format!("write(File(\"{file}\"))")}),
            ),
            ("open_document_copy", json!({"path":file})),
            ("link_open", json!({"path":file})),
        ] {
            assert!(needed(tool, &args), "{tool} {args}");
        }
    }
}
