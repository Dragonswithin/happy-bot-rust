//! The advertised schema and the dispatcher share an allowlist. A model
//! cannot re-enable a disabled group by guessing an operation's name.
//! Risk comes from each catalog entry, raised per call before approval by
//! `controls::danger` and the desktop owners' `desktop::classify`.
//! File, archive, trash and shell operations are judged per call by `gate`
//! (risk, precheck, approval wording) before the permission gate asks.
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
    attachments, context, permissions, search,
};
pub(super) use connected::Connected;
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
                args["properties"]["model"]["enum"] = json!(candidates);
                let names=candidates.iter().map(|n|json!({"name":n,"best_for":c.models[n].routing_hint,"vision":c.models[n].vision,"private_service":c.models[n].private()})).collect::<Vec<_>>();
                description = format!(
                    "Hand this request to another configured model. Call alone. Choices: {}",
                    json!(names)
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
async fn invoke(turn: &mut Turn, name: &str, args: &Value) -> Result<Answer> {
    match name {
        "search_documents" => Ok(super::meaning::tool(
            turn.session.clone(),
            required(args, "query")?,
            limit(args, "limit", 5, 10),
        )
        .await?
        .into()),
        "calculate" => Ok(super::answers::tool(
            required(args, "expression")?,
            turn.dry || turn.session.settings().value.agent.local_only,
        )
        .await?
        .into()),
        n if super::controls::NAMES.contains(&n) => {
            Ok(super::controls::run(&turn.session, n, args).await?.into())
        }
        n if super::reminders::NAMES.contains(&n) => Ok(super::reminders::run(n, args)?.into()),
        n if super::system_tools::NAMES.contains(&n) => {
            Ok(super::system_tools::run(turn, n, args).await?.into())
        }
        n if super::tasks::NAMES.contains(&n) => {
            let (s, n, args) = (turn.session.clone(), n.to_owned(), args.clone());
            Ok(
                super::api::blocking(move || super::tasks::run(&s, &n, &args))
                    .await?
                    .into(),
            )
        }
        n if super::photos::NAMES.contains(&n) => {
            let (text, card) = super::photos::run(&turn.session.settings().value, args).await?;
            Ok(Answer {
                text,
                card,
                ..Default::default()
            })
        }
        n if super::pim::MAIL.contains(&n) => {
            Ok(
                super::pim::mail_tool(&turn.session.settings().value, n, args)
                    .await?
                    .into(),
            )
        }
        n if super::routines::NAMES.contains(&n) => {
            let (s, n, args) = (turn.session.clone(), n.to_owned(), args.clone());
            Ok(
                super::api::blocking(move || super::routines::run(&s, &n, &args))
                    .await?
                    .into(),
            )
        }
        n if super::office::NAMES.contains(&n) => {
            let workspace = turn.chat.workspace.clone();
            Ok(super::office::run(&turn.session, &workspace, n, args)
                .await?
                .into())
        }
        n if super::home::NAMES.contains(&n) => {
            Ok(super::home::run(&turn.session.settings().value, n, args)
                .await?
                .into())
        }
        n if super::pim::NAMES.contains(&n) => {
            Ok(super::pim::run(&turn.session.settings().value, n, args)
                .await?
                .into())
        }
        "select_workspace" => {
            turn.chat.workspace = workspace(required(args, "folder")?)?;
            Ok(format!("Project folder for this chat: {}", turn.chat.workspace).into())
        }
        "delegate_to_model" => {
            let target = required(args, "model")?.to_owned();
            Ok(Answer {
                text: format!("Continue this request with {target}."),
                delegate: Some(target),
                ..Default::default()
            })
        }
        "ask_user" | "suggest_next" => basics::choices(name, args),
        "search_files" => Ok(json!(
            search::files(
                turn.session.clone(),
                required(args, "query")?.into(),
                limit(args, "limit", 10, 20)
            )
            .await?
        )
        .to_string()
        .into()),
        "search_web" => Ok(json!(
            search::web(
                &turn.session,
                required(args, "query")?,
                limit(args, "limit", 8, 20)
            )
            .await?
        )
        .to_string()
        .into()),
        "research_web" => {
            let query = required(args, "query")?;
            let mut results = Vec::new();
            if let Some(subjects) = args["subjects"].as_array() {
                if !(2..=3).contains(&subjects.len()) {
                    return Err(Fault::invalid("Compare two or three subjects."));
                }
                for subject in subjects {
                    let subject = subject
                        .as_str()
                        .ok_or_else(|| Fault::invalid("Give the subject name."))?;
                    results.extend(
                        search::web(&turn.session, &format!("{query} {subject}"), 5).await?,
                    );
                }
            } else {
                results = search::web(&turn.session, query, 10).await?;
            }
            Ok(json!(results).to_string().into())
        }
        "make_picture" => {
            let (text, card) = super::pictures::tool(&turn.session, args).await?;
            Ok(Answer {
                text,
                card: Some(card),
                ..Default::default()
            })
        }
        "set_wallpaper" => Ok(super::wallpapers::set(args).await?.into()),
        "wallpaper_choices" => {
            let (text, card) = super::wallpapers::choices(&turn.session, args).await?;
            Ok(Answer {
                text,
                card,
                ..Default::default()
            })
        }
        n if apps::NAMES.contains(&n) => {
            let terminal = turn.session.settings().value.agent.terminal.clone();
            Ok(apps::run(n, args, &terminal).await?.into())
        }
        n if defaults::NAMES.contains(&n) => Ok(defaults::run(n, args).await?.into()),
        n if visibility::NAMES.contains(&n) => Ok(visibility::run(n, args).await?.into()),
        n if updates::NAMES.contains(&n) => Ok(updates::run(n, args).await?.into()),
        n if phone::NAMES.contains(&n) => Ok(phone::run(n, args).await?.into()),
        "search_software" => {
            let reply = software::search(args).await?;
            Ok(Answer {
                text: reply.text,
                receipt: Some(reply.shown),
                ..Default::default()
            })
        }
        "browser_bookmarks" => Ok(pages::run(name, args).await?.into()),
        n if places::NAMES.contains(&n) || n == "read_web_page" => {
            // Settings can change while the approval waits. Check Local Only again here.
            if turn.session.settings().value.agent.local_only {
                return Err(Fault::denied(
                    "Local only is enabled. This connection was declined.",
                ));
            }
            if n == "read_web_page" {
                return Ok(pages::run(n, args).await?.into());
            }
            let placed = places::run(n, args).await?;
            Ok(Answer {
                text: placed.text,
                card: placed.card,
                ..Default::default()
            })
        }
        "list_app_tools" | "use_app_tool" => {
            Ok(turn.connected.run(&turn.session, name, args).await?.into())
        }
        n if n.contains("__") => Ok(turn.connected.run(&turn.session, n, args).await?.into()),
        n if desktop::owns(n) => Ok(desktop::run(&turn.session, n, args).await?.into()),
        n if gate::owns(n) => gate::run(turn, n, args).await,
        _ => basics::run(turn, name, args).await,
    }
}
fn summary(name: &str, args: &Value) -> String {
    let verb = match name {
        "remember" => "Remember".into(),
        "forget" => "Forget facts about".into(),
        n => {
            let s = n.replace('_', " ");
            let mut it = s.chars();
            it.next()
                .map_or_else(String::new, |c| c.to_uppercase().to_string() + it.as_str())
        }
    };
    let extra = [
        "path",
        "folder",
        "file",
        "query",
        "command",
        "name",
        "fact",
        "about",
        "title",
        "message",
        "action",
        "expression",
        "text",
    ]
    .iter()
    .find_map(|&key| args[key].as_str())
    .unwrap_or_default();
    format!("{verb} {}", extra.chars().take(180).collect::<String>())
        .trim()
        .into()
}
/// Service-dependent approval: some `change` calls need approval each time
/// depending on what they touch (security devices, uploaded attachments).
async fn escalated(c: &Config, name: &str, args: &Value) -> bool {
    super::pim::danger(name, args) || super::home::danger(c, name, args).await
}
pub(super) async fn dispatch(turn: &mut Turn, specs: &[Value], calls: &[Value]) -> Result<Next> {
    let mut next = Next::Continue;
    let mut denied = false;
    for call in calls {
        let name = call["name"].as_str().unwrap_or_default();
        // Bind "undo the latest" before displaying the prompt. A different
        // action can land in the journal while the person is deciding.
        let entry = (name == "undo_change")
            .then(|| super::undo::target(call["arguments"]["id"].as_str().unwrap_or("")).ok())
            .flatten();
        let bound;
        let call = if name == "undo_change" && call["arguments"].is_object() {
            let mut exact = call.clone();
            exact["arguments"]["id"] = entry
                .as_ref()
                .map(|v| v["id"].clone())
                .unwrap_or_else(|| json!("unavailable"));
            bound = exact;
            &bound
        } else {
            call
        };
        let args = &call["arguments"];
        let settings = turn.session.settings();
        let config = &settings.value;
        let info = &CATALOG[catalog_name(name)];
        let spec = specs.iter().find(|s| s["name"] == name);
        let connected = turn.connected.risk(name, args);
        let desktop_risk = desktop::classify(name, args).await;
        let moves = turn
            .completed
            .iter()
            .filter(|k| k.starts_with("move_path:"))
            .count();
        let assessed = gate::assess(&turn.chat.workspace, name, args, moves);
        let risk = if let Some((risk, _)) = connected {
            risk
        } else if let Some(judged) = &assessed {
            judged.risk
        } else if let Some(risk) = desktop_risk {
            risk
        } else if super::controls::danger(name, args)
            || escalated(config, name, args).await
            || entry.as_ref().is_some_and(|e| {
                matches!(
                    e["kind"].as_str(),
                    Some(
                        "file_created"
                            | "file_replaced"
                            | "copied"
                            | "file_appended"
                            | "widget_added"
                            | "output_created"
                    )
                )
            })
        {
            "danger"
        } else {
            info["risk"].as_str().unwrap_or("danger")
        };
        let private = search::private_arguments(call, &|s| {
            search::private(s, config, &turn.session.token, false)
        });
        let label = if private {
            "Protected data".into()
        } else if let Some(undo) = entry.as_ref() {
            format!("Undo {}", undo["summary"].as_str().unwrap_or("change"))
        } else if let Some(judged) = &assessed {
            judged.summary.clone()
        } else {
            summary(name, args)
        };
        let call_id = &call["id"];
        let display = if private { json!({}) } else { args.clone() };
        turn.emit(json!({"type":"tool_call","id":call_id,"name":name,"risk":risk,"arguments":display,"summary":label})).await?;
        let key = format!("{name}:{args}");
        let count = turn.repeats.entry(key.clone()).or_default();
        *count += 1;
        let repeated = info["allow_repeated_calls"] != true
            && (*count > 3 || risk != "read" && turn.completed.contains(&key));
        let mut ran = false;
        let result = async {
            if denied {
                return Err(Fault::denied("Stopped after the user declined a step."));
            }
            let Some(spec) = spec.filter(|_| enabled(config, catalog_name(name))) else {
                return Err(Fault::invalid("That tool is unavailable."));
            };
            if private {
                return Err(Fault::new(
                    "private",
                    "Remove protected data from the action.",
                ));
            }
            if repeated {
                return Err(Fault::invalid(
                    "Already tried. Check the result and choose a different approach.",
                ));
            }
            if calls.len() > 1 && info["requires_separate_call"] == true {
                return Err(Fault::invalid("Call this tool on its own."));
            }
            validate(args, &spec["parameters"])?;
            if let Some(problem) = assessed.as_ref().and_then(|a| a.problem.clone()) {
                return Err(problem);
            }
            let force = match name {
                "search_files" => Source::files(config)?.server.approve_each_call,
                "search_web" | "research_web" => Source::web(config)?.server.approve_each_call,
                _ => connected.is_some_and(|(_, force)| force),
            };
            let reason = assessed.as_ref().map(|a| a.reason.as_str());
            if let Err(e) = permissions::check_with(turn, call, risk, &label, reason, force).await {
                denied = e.code == "denied";
                return Err(e);
            }
            ran = true;
            let current = &turn.session.settings().value;
            if !enabled(current, catalog_name(name)) {
                return Err(Fault::denied("This tool has been switched off."));
            }
            // Only a type_text call approved as danger may type into a web page field.
            let marked;
            let args = if name == "type_text" && desktop_risk == Some("danger") {
                let mut copy = args.clone();
                copy[gui::WEB_APPROVED] = true.into();
                marked = copy;
                &marked
            } else {
                args
            };
            let scope = assessed
                .as_ref()
                .map_or_else(|| gate::Call::unassessed(call_id), |a| a.call(call_id));
            let answer = gate::scope(scope, invoke(turn, name, args)).await?;
            if search::private(&answer.text, current, &turn.session.token, false) {
                return Err(Fault::new("private", "The result contains protected data."));
            }
            Ok(answer)
        }
        .await;
        let ok = result.is_ok();
        if ran && !ok {
            let _ = permissions::audit(call, risk, "failed");
        }
        if ok {
            turn.completed.insert(key);
        }
        if risk != "read" {
            turn.actions.push(json!({"name":name,"summary":label,"risk":risk,"outcome":if ok{"done"}else if denied{"denied"}else{"failed"}}));
        }
        let mut answer = result.unwrap_or_else(|e| Answer::from(e.message));
        if let Some(target) = answer.delegate {
            next = Next::Delegate(target);
        } else if ok && info["ends_turn"] == true {
            if info["follows_answer"] == true && !turn.answered {
                answer
                    .text
                    .push_str("\nWrite the answer now. The buttons are already displayed.");
            } else {
                next = Next::Finish("answered");
            }
        }
        let text = answer.text.chars().take(40_000).collect::<String>();
        turn.chat.messages.push(json!({"role":"tool","text":text,"tool_call_id":call_id,"private":info["private"]==true}));
        let mut event = json!({"type":"tool_result","id":call_id,"name":name,"ok":ok,"text":text.chars().take(2000).collect::<String>()});
        if answer.show {
            event["show_text"] = true.into();
        }
        if let Some(receipt) = answer.receipt.take() {
            event["text"] = receipt.chars().take(2000).collect::<String>().into();
            event["show_text"] = true.into();
        }
        if let Some(card) = answer.card {
            event["card"] = card;
        }
        turn.emit(event).await?;
    }
    if denied {
        turn.emit(json!({"type":"text_delta","text":"I stopped when approval was withheld. The requested action did not run."})).await?;
        return Ok(Next::Finish("denied"));
    }
    Ok(next)
}

/// Export only implemented built-in tools. Other programs cannot answer an
/// approval or reuse an interactive grant, even while that chat is open.
pub(super) async fn serve(
    session: std::sync::Arc<super::Session>,
    r: &super::api::Input,
) -> Result {
    let settings = session.settings();
    let config = &settings.value;
    if !config.agent.serve_tools {
        return Err(Fault::denied(
            "Lending tools to other programs is switched off.",
        ));
    }
    let mut specs = registry(config, &Model::default(), false, false, &[]);
    // Selection and undo are stateful, and memory belongs to the assistant.
    specs.retain(|v| {
        !matches!(
            v["name"].as_str(),
            Some(
                "select_workspace"
                    | "undo_change"
                    | "remember"
                    | "recall"
                    | "forget"
                    | "recent_activity"
                    | "tool_usage"
            )
        )
    });
    if r.path == "/tools/catalog" {
        return Ok(
            json!({"ok":true,"tools":specs.iter().map(|s|json!({"name":s["name"],"description":s["description"],"inputSchema":s["parameters"]})).collect::<Vec<_>>()}),
        );
    }
    let name = r.arg("name");
    let spec = specs
        .iter()
        .find(|t| t["name"] == name)
        .ok_or_else(|| Fault::missing("That tool is unavailable."))?;
    let args = r
        .body
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    validate(&args, &spec["parameters"])?;
    if search::private_arguments(&args, &|v| search::private(v, config, &session.token, true)) {
        return Err(Fault::denied(
            "Remove protected data before calling a tool.",
        ));
    }
    let assessed = gate::assess("", name, &args, 0);
    if let Some(problem) = assessed.as_ref().and_then(|a| a.problem.clone()) {
        return Ok(json!({"ok":true,"succeeded":false,"text":problem.message}));
    }
    let risk = if let Some(risk) = desktop::classify(name, &args).await {
        risk
    } else if let Some(judged) = &assessed {
        judged.risk
    } else if super::controls::danger(name, &args) || escalated(config, name, &args).await {
        "danger"
    } else {
        CATALOG[catalog_name(name)]["risk"]
            .as_str()
            .unwrap_or("danger")
    };
    let force = match name {
        "search_files" => Source::files(config)?.server.approve_each_call,
        "search_web" | "research_web" => Source::web(config)?.server.approve_each_call,
        _ => false,
    };
    let call = json!({"name":name,"arguments":args});
    if force || permissions::needs_approval(&config.approval_policy, risk) {
        permissions::audit(&call, risk, "refused for another program")?;
        return Ok(
            json!({"ok":true,"succeeded":false,"text":"This operation needs approval in Happy Bot."}),
        );
    }
    permissions::audit(&call, risk, "ran for another program")?;
    let mut turn = Turn::external(session)?;
    let scope = assessed.map(|a| a.call(&Value::Null)).unwrap_or_default();
    let result = gate::scope(scope, invoke(&mut turn, name, &args)).await;
    let (ok, text) = match result {
        Ok(answer) => (true, answer.text),
        Err(e) => (false, e.message),
    };
    if search::private(&text, config, &turn.session.token, true) {
        return Err(Fault::denied("The result contains private data."));
    }
    Ok(json!({"ok":true,"succeeded":ok,"text":text}))
}
