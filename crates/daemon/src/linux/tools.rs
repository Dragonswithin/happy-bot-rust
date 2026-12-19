//! The advertised schema and the dispatcher share an allowlist. A model
//! cannot re-enable a disabled group by guessing an operation's name.
//! Risk comes from each catalog entry, raised per call before approval by
//! `controls::danger` and the desktop owners' `desktop::classify`.
//! File, archive, trash and shell operations are judged per call by `gate`
//! (risk, precheck, approval wording) before the permission gate asks.
//! This module owns the catalog, the per-request registry and argument
//! validation; `operations` routes a call to its owner and `approval` runs
//! calls through the permission gate for chat turns and lent tools.
mod approval;
mod apps;
mod archives;
mod basics;
mod browser;
mod connected;
mod conversions;
mod defaults;
mod desktop;
mod developer;
mod files;
pub(super) mod gate;
mod git;
mod gui;
mod host;
mod inspect;
mod inventory;
mod listing;
mod moves;
mod notifications;
mod observe;
mod operations;
mod outputs;
mod package_commands;
mod pages;
mod panels;
mod paths;
mod phone;
mod places;
mod public;
mod renames;
pub(super) mod reversal;
mod sandbox;
mod screen;
mod services;
mod shell;
mod shell_read_forms;
mod shell_read_git;
mod shell_read_line;
mod shell_read_options;
mod shell_read_scripts;
mod shell_read_system;
mod shell_read_walks;
mod shell_read_word;
mod shell_reads;
#[cfg(test)]
mod shell_reads_tests;
mod shell_risk;
mod shell_rules;
mod shell_words;
mod software;
mod terminal;
mod transfer;
mod trash;
mod updates;
mod visibility;
mod weather;
mod widgets;
mod window_scripts;
mod windows;
mod workspace;
use super::{
    api::{Fault, Result},
    assistant::{Next, Turn},
    attachments, context, permissions, redaction, search,
};
pub(super) use approval::{Repeats, dispatch, serve};
pub(super) use connected::{Connected, alias as bridged_name};
pub(super) use desktop::undo as undo_desktop;
pub(super) use gui::window_controls;
use happy_bot_core::{
    schema::{Config, Model},
    search::Source,
};
use serde_json::{Value, json};
pub(super) use shell::progress as tool_progress;
use std::sync::LazyLock;
pub(super) use visibility::after_turn;

// Descriptions and JSON schemas from Happy Bot KDE's MIT-licensed tool catalogue.
// Only implemented, configured operations are offered for each request.
static CATALOG: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("tools/catalog.json")).expect("bundled tool catalog")
});
pub(super) fn enabled(c: &Config, name: &str) -> bool {
    let group = CATALOG[name]["group"].as_str().unwrap_or_default();
    !c.agent.disabled_tool_groups.iter().any(|g| {
        g == group || g == "files" && matches!(name, "select_workspace" | "search_documents")
    })
}
pub(super) fn registry(
    c: &Config,
    m: &Model,
    buttons: bool,
    dry: bool,
    candidates: &[String],
) -> Vec<Value> {
    let mut items = vec![];
    for (name, info) in CATALOG.as_object().unwrap() {
        if !enabled(c, name) || dry && info["risk"] != "read" {
            continue;
        }
        let mut args = info["parameters"].clone();
        let mut description = info["description"].as_str().unwrap_or_default().to_owned();
        let mut alias = name.as_str();
        match name.as_str() {
            "calculate" | "select_workspace" => (),
            "search_documents"
                if !c.semantic_search.folders.is_empty()
                    && !c.agent.disabled_tool_groups.iter().any(|g| g == "files") => {}
            n if super::pim::offered(c, n) => (),
            n if super::home::offered(c, n) => (),
            n if super::office::NAMES.contains(&n) => (),
            n if super::photos::offered(c, m, n) => {
                super::photos::describe(c, &mut description, &mut args)
            }
            n if super::controls::NAMES.contains(&n)
                || super::reminders::NAMES.contains(&n)
                || super::tasks::NAMES.contains(&n)
                || super::routines::NAMES.contains(&n) => {}
            n if super::system_tools::NAMES.contains(&n) => (),
            "ask_user" | "suggest_next" if buttons && !dry => (),
            "delegate_to_model" if !candidates.is_empty() && !dry => {
                let mut sorted = candidates.to_vec();
                sorted.sort();
                sorted.dedup();
                args["properties"]["model"]["enum"] = json!(sorted);
                description = format!(
                    "Hand the conversation to another configured model. Call this tool on its own. Honor any requested model or location; if none matches, tell the user. Available models: {}",
                    delegate_choices(c, &sorted)
                );
            }
            "index__search" if Source::files(c).is_ok() => {
                alias = "search_files";
                args = search_args();
            }
            "web__search" if Source::web(c).is_ok() => {
                alias = "search_web";
                args = search_args();
            }
            "research_web" if Source::web(c).is_ok() => (),
            "make_picture" if super::pictures::offered(c) => {
                description = super::pictures::description(c);
            }
            "set_wallpaper" | "wallpaper_choices" => (),
            "recall" if context::allows_context(c, m) => (),
            "recall" => continue,
            // What these read inside applications stays with models the
            // context policy lets see it (`ask_stream._model_registry`).
            "ui_snapshot" | "ui_get_text" if !context::shows_private_results(c, m) => continue,
            n if basics::NAMES.contains(&n) || gate::owns(n) => (),
            n if apps::NAMES.contains(&n)
                || defaults::NAMES.contains(&n)
                || visibility::NAMES.contains(&n)
                || software::NAMES.contains(&n)
                || updates::NAMES.contains(&n)
                || phone::NAMES.contains(&n)
                || n == "browser_bookmarks" => {}
            // Public services stay out of the request while Local Only is on.
            n if (places::NAMES.contains(&n) || n == "read_web_page") && !c.agent.local_only => {}
            n if desktop::offered(n) => (),
            _ => continue,
        }
        items.push(json!({"name":alias,"description":description,"parameters":args}));
    }
    items
}
/// The candidates as the reference describes them to the router, keys in its
/// order (`ask_stream._delegate_tool`).
fn delegate_choices(c: &Config, names: &[String]) -> String {
    let rows = names
        .iter()
        .map(|n| {
            let m = &c.models[n];
            let tools = json!(m.routing_profile.tools.unwrap_or_default());
            let fields = [
                ("name", json!(n)),
                ("model", json!(m.model)),
                ("best_for", json!(m.routing_hint)),
                ("vision", json!(m.vision)),
                ("context_tokens", json!(m.context_window)),
                ("tools", tools),
                (
                    "on_this_computer",
                    json!(happy_bot_core::loopback(&m.base_url)),
                ),
                ("private_service", json!(m.private())),
            ];
            let body = fields
                .iter()
                .map(|(k, v)| format!("{}: {}", json!(k), context::python_json(v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{body}}}")
        })
        .collect::<Vec<_>>();
    format!("[{}]", rows.join(", "))
}
fn search_args() -> Value {
    json!({"type":"object","properties":{"query":{"type":"string"},"limit":{"type":"integer","minimum":1,"maximum":20}},"required":["query"]})
}
fn catalog_name(name: &str) -> &str {
    match name {
        "search_files" => "index__search",
        "search_web" => "web__search",
        n => n,
    }
}
pub(super) fn workspace(raw: &str) -> Result<String> {
    let path = attachments::checked_path(raw)?;
    if !path.is_dir() {
        return Err(Fault::invalid("Choose an existing project folder."));
    }
    Ok(path.to_string_lossy().into_owned())
}
fn required<'a>(args: &'a Value, name: &str) -> Result<&'a str> {
    args[name]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Fault::invalid(format!("Enter {name}.")))
}
fn limit(args: &Value, key: &str, default: usize, max: usize) -> usize {
    args[key]
        .as_u64()
        .map_or(default, |n| (n as usize).clamp(1, max))
}
fn validate(args: &Value, schema: &Value) -> Result<()> {
    let Some(obj) = args.as_object() else {
        return Err(Fault::invalid("Tool arguments must be an object."));
    };
    for name in schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if obj.get(name).is_none_or(Value::is_null) {
            return Err(Fault::invalid(format!("Missing {name}.")));
        }
    }
    for (key, v) in obj {
        let p = &schema["properties"][key];
        let ok = match p["type"].as_str() {
            Some("string") => v.is_string(),
            Some("array") => v.is_array(),
            Some("object") => v.is_object(),
            Some("number") => v.is_number(),
            Some("integer") => v.is_i64() || v.is_u64(),
            Some("boolean") => v.is_boolean(),
            _ => !p.is_null() || schema["additionalProperties"] == true,
        };
        if !ok
            || p["enum"]
                .as_array()
                .is_some_and(|values| !values.contains(v))
        {
            return Err(Fault::invalid(format!("Check the value of {key}.")));
        }
    }
    Ok(())
}
#[derive(Default)]
struct Answer {
    text: String,
    card: Option<Value>,
    show: bool,
    /// A shorter user-facing receipt shown instead of the model text (`ToolResult.user_text`).
    receipt: Option<String>,
    delegate: Option<String>,
}
impl From<String> for Answer {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}
