//! The advertised schema and the dispatcher share an allowlist. A model
//! cannot re-enable a disabled group by guessing an operation's name.
//! Risk comes from each catalog entry, raised per call before approval by
//! `controls::danger` and the desktop owners' `desktop::classify`.
//! File, archive, trash and shell operations are judged per call by `gate`
//! (risk, precheck, approval wording) before the permission gate asks.
//! This module owns the catalog, the per-request registry and argument
//! validation; `operations` routes a call to its owner and `approval` runs
//! calls through the permission gate for chat turns and lent tools.
//! A Happy Bot without a desktop offers no tool that needs one (`desktop_only`).
#[cfg(windows)]
mod absent;
#[cfg(target_os = "linux")]
mod app_commands;
mod approval;
mod apps;
mod archives;
mod basics;
#[cfg(target_os = "linux")]
mod browser;
mod connected;
mod conversions;
#[cfg(target_os = "linux")]
mod defaults;
#[cfg(target_os = "linux")]
mod desktop;
mod desktop_only;
mod developer;
#[cfg(any(windows, test))]
mod differences;
mod files;
pub(super) mod gate;
#[cfg(any(target_os = "linux", feature = "commands"))]
mod git;
#[cfg(target_os = "linux")]
mod gui;
#[cfg(target_os = "linux")]
mod host;
mod inspect;
#[cfg(target_os = "linux")]
mod inventory;
mod listing;
mod moves;
#[cfg(target_os = "linux")]
mod notifications;
mod observe;
mod operations;
mod order;
mod outputs;
#[cfg(target_os = "linux")]
mod package_commands;
mod pages;
#[cfg(target_os = "linux")]
mod panels;
mod paths;
#[cfg(target_os = "linux")]
mod phone;
mod places;
#[cfg(any(all(windows, feature = "commands"), test))]
mod powershell_reads;
mod public;
mod renames;
pub(super) mod reversal;
#[cfg(target_os = "linux")]
pub(super) mod sandbox;
#[cfg(all(windows, feature = "commands"))]
#[path = "tools/sandbox/windows.rs"]
pub(super) mod sandbox;
#[cfg(any(windows, test))]
mod scan;
#[cfg(target_os = "linux")]
mod screen;
#[cfg(target_os = "linux")]
mod services;
#[cfg(any(target_os = "linux", feature = "commands"))]
mod shell;
#[cfg(target_os = "linux")]
mod shell_read_forms;
#[cfg(target_os = "linux")]
mod shell_read_git;
#[cfg(target_os = "linux")]
mod shell_read_line;
#[cfg(target_os = "linux")]
mod shell_read_options;
#[cfg(target_os = "linux")]
mod shell_read_scripts;
#[cfg(target_os = "linux")]
mod shell_read_system;
#[cfg(target_os = "linux")]
mod shell_read_walks;
#[cfg(target_os = "linux")]
mod shell_read_word;
#[cfg(target_os = "linux")]
mod shell_reads;
#[cfg(all(test, target_os = "linux"))]
mod shell_reads_tests;
#[cfg(target_os = "linux")]
mod shell_risk;
#[cfg(target_os = "linux")]
mod shell_rules;
#[cfg(target_os = "linux")]
mod shell_words;
#[cfg(target_os = "linux")]
mod software;
#[cfg(target_os = "linux")]
mod terminal;
mod transfer;
mod trash;
#[cfg(target_os = "linux")]
mod updates;
#[cfg(target_os = "linux")]
mod visibility;
#[cfg(target_os = "linux")]
mod weather;
#[cfg(target_os = "linux")]
mod widgets;
#[cfg(target_os = "linux")]
mod window_scripts;
#[cfg(target_os = "linux")]
mod windows;
#[cfg(any(windows, test))]
mod wording;
#[cfg(target_os = "linux")]
mod workspace;
use super::{
    api::{Fault, Result},
    assistant::{Next, Turn},
    attachments, context, permissions, redaction, search,
};
#[cfg(windows)]
use absent::*;
#[cfg(target_os = "linux")]
pub(super) use approval::summary;
pub(super) use approval::{Repeats, dispatch, serve};
#[cfg(target_os = "linux")]
pub(super) use apps::expand;
pub(super) use connected::{Connected, alias as bridged_name};
#[cfg(target_os = "linux")]
pub(super) use desktop::undo as undo_desktop;
pub(super) use desktop_only::needs_desktop;
pub(super) use gui::window_controls;
use happy_bot_core::{
    schema::{Config, Model},
    search::Source,
};
use serde_json::{Value, json};
#[cfg(target_os = "linux")]
pub(super) use shell::progress as tool_progress;
use std::sync::LazyLock;
pub(super) use visibility::after_turn;

// Descriptions and JSON schemas from Happy Bot KDE's MIT-licensed tool catalogue.
// Only implemented, configured operations are offered for each request.
static CATALOG: LazyLock<Value> = LazyLock::new(|| {
    #[cfg_attr(not(windows), expect(unused_mut))]
    let mut catalog =
        serde_json::from_str(include_str!("tools/catalog.json")).expect("bundled tool catalog");
    #[cfg(windows)]
    wording::apply(&mut catalog);
    catalog
});
/// Whether this computer can run commands in isolation. Linux says so when one
/// is started, because bubblewrap can be installed at any time.
pub(super) fn commands_offered() -> bool {
    #[cfg(all(windows, feature = "commands"))]
    return sandbox::offered();
    #[cfg(not(all(windows, feature = "commands")))]
    cfg!(target_os = "linux")
}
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
    let no_desktop = super::always_on::on();
    for (name, info) in CATALOG.as_object().unwrap() {
        if !enabled(c, name) || dry && info["risk"] != "read" {
            continue;
        }
        if no_desktop && needs_desktop(name) {
            continue;
        }
        let mut args = info["parameters"].clone();
        let mut description = info["description"].as_str().unwrap_or_default().to_owned();
        match name.as_str() {
            "calculate" | "select_workspace" => (),
            "search_documents"
                if !c.semantic_search.folders.is_empty()
                    && !c.agent.disabled_tool_groups.iter().any(|g| g == "files") => {}
            n if super::pim::offered(c, n) => (),
            // A computer without its own calendar or contacts can ask a phone for them.
            n if super::phone::provider::stands_in(n) => (),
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
            "research_web" if Source::web(c).is_ok() => (),
            "make_picture" if super::pictures::offered(c) => {
                description = super::pictures::description(c);
            }
            "set_wallpaper" | "wallpaper_choices" if cfg!(target_os = "linux") => (),
            "recall" if context::allows_context(c, m) => (),
            "recall" => continue,
            // What these read inside applications stays with models the
            // context policy lets see it (`ask_stream._model_registry`).
            "ui_snapshot" | "ui_get_text" | "app_commands"
                if !context::shows_private_results(c, m) =>
            {
                continue;
            }
            n if (shell::NAMES.contains(&n) || git::NAMES.contains(&n)) && !commands_offered() => {
                continue;
            }
            n if basics::NAMES.contains(&n) || gate::owns(n) => (),
            n if apps::NAMES.contains(&n)
                || defaults::NAMES.contains(&n)
                || visibility::NAMES.contains(&n)
                || software::NAMES.contains(&n)
                || updates::NAMES.contains(&n)
                || phone::offered(n)
                || n == "browser_bookmarks" && cfg!(target_os = "linux") => {}
            // Public services stay out of the request while Local Only is on.
            n if (places::NAMES.contains(&n) || n == "read_web_page") && !c.agent.local_only => {}
            n if desktop::offered(n) => (),
            _ => continue,
        }
        items.push(json!({"name":name,"description":description,"parameters":args}));
    }
    // The reference's order: built-ins as it builds them, then the late tools
    // (`order::LATE`), which `Connected::extend` moves after connected apps.
    let place = |v: &Value| {
        let name = v["name"].as_str().unwrap_or_default();
        order::LATE
            .iter()
            .position(|n| *n == name)
            .map(|i| order::ORDER.len() + 1 + i)
            .or_else(|| order::ORDER.iter().position(|n| *n == name))
            .unwrap_or(order::ORDER.len())
    };
    items.sort_by_key(place);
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
