//! Running a model's tool calls: risk for each call (catalog entry, per-call
//! classifiers, connected servers), the approval prompt with its summary,
//! journaling and the events a turn emits (`dispatch`, the reference
//! `agent_loop.run_turn` rules for repeated, finished, malformed and
//! separate calls, withheld approval and answer buttons), and the same path
//! for programs the user lends tools to (`serve`). An approval that nobody
//! could be asked for, on a computer without a desktop, ends the turn like a
//! withheld one and says why (`permissions`).
use super::operations::invoke;
use super::*;
use crate::session::undo;

/// Marks a `type_text` call approved for a web page's field. No model can send
/// this key: calls are validated before it is added.
pub(super) const WEB_APPROVED: &str = "\u{0}web_typing_approved";

pub(in crate::session) fn summary(name: &str, args: &Value) -> String {
    let verb = match name {
        "remember" => "Remember".into(),
        "forget" => "Forget facts about".into(),
        // A run of pictures that a phone sent by itself is one line of the history.
        "save_from_phone" if args["count"].as_u64().is_some_and(|n| n > 1) => format!(
            "Save {} files from phone{}",
            args["count"],
            if args["folder"].is_string() {
                " into"
            } else {
                ""
            }
        ),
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
    super::super::pim::danger(name, args) || super::super::home::danger(c, name, args).await
}
/// Identical consecutive calls within a turn, across its models
/// (`agent_loop.RepeatedCalls`); the third in a row is not run.
#[derive(Default)]
pub(in crate::session) struct Repeats {
    key: Option<String>,
    count: usize,
    last_ok: bool,
}
impl Repeats {
    fn observe(&mut self, key: &str) -> bool {
        if self.key.as_deref() != Some(key) {
            self.key = Some(key.to_owned());
            self.count = 0;
        }
        self.count += 1;
        self.count >= 3
    }
}
const ALREADY_DONE: &str = "Not run: this exact step already succeeded earlier in this request; its result is above. Do not repeat finished steps. Continue with what is left, or answer the user.";

/// Run one reply's tool calls in order and record them (`agent_loop.run_turn`'s
/// `dispatch`). After a withheld approval the rest are skipped and the turn
/// ends with an explanation; a tool that ends the turn, or the model
/// repeating only a step it was already warned about, ends it too.
pub(in crate::session) async fn dispatch(
    turn: &mut Turn,
    specs: &[Value],
    calls: &[Value],
) -> Result<Next> {
    let mut next = Next::Continue;
    let mut handed_back = false;
    let mut denied: Option<String> = None;
    // Why, when nobody could be asked (`permissions::check_with` without a desktop).
    let mut unasked: Option<String> = None;
    let warned = (turn.repeats.count >= 3)
        .then(|| turn.repeats.key.clone())
        .flatten();
    let mut only_warned_repeats = warned.is_some();
    for call in calls {
        let call_id = &call["id"];
        if denied.is_some() {
            turn.chat.messages.push(json!({"role":"tool","text":"Skipped after approval was withheld.","tool_call_id":call_id}));
            continue;
        }
        let name = call["name"].as_str().unwrap_or_default();
        // Bind "undo the latest" before displaying the prompt. A different
        // action can land in the journal while the person is deciding.
        let entry = (name == "undo_change")
            .then(|| undo::target(call["arguments"]["id"].as_str().unwrap_or("")).ok())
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
        let arguments_error = call["arguments_error"].as_str().unwrap_or_default();
        let settings = turn.session.settings();
        let config = &settings.value;
        let info = &CATALOG[name];
        let spec = specs.iter().find(|s| s["name"] == name);
        let connected = turn.connected.risk(name, args);
        let desktop_risk = desktop::classify(name, args).await;
        let moves = turn
            .succeeded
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
        } else if super::super::controls::danger(name, args)
            || escalated(config, name, args).await
            || entry.as_ref().is_some_and(undo::removes)
        {
            "danger"
        } else if phone::only_looks(name, args) {
            "read"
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
        let display = if private { json!({}) } else { args.clone() };
        turn.emit(json!({"type":"tool_call","id":call_id,"name":name,"risk":risk,"arguments":display,"summary":label})).await?;
        let key = format!("{name}:{args}");
        let repeat_key = format!("{key}:{arguments_error}");
        let blocked = turn.repeats.observe(&repeat_key);
        only_warned_repeats =
            only_warned_repeats && blocked && Some(&repeat_key) == warned.as_ref();
        let already_done = risk == "danger" && turn.succeeded.contains(&key);
        let mut outcome = "not_run";
        let mut user_text = None;
        let mut ran = false;
        let mut before = String::new();
        let result = if already_done {
            user_text = Some("Skipped this step because it already succeeded.");
            Err(Fault::invalid(ALREADY_DONE))
        } else if blocked {
            let previous = if turn.repeats.last_ok {
                user_text = Some("Skipped a duplicate step. Its result is already available.");
                "Use the previous result."
            } else {
                user_text = Some("Skipped an identical retry after the previous error.");
                "Review the previous error before trying a different approach."
            };
            Err(Fault::invalid(format!(
                "Skipped this repeated call with identical arguments. {previous} Continue with the remaining work or answer the user."
            )))
        } else if !arguments_error.is_empty() {
            Err(Fault::invalid(format!(
                "The call was not run: {arguments_error}. Send the arguments as a JSON object."
            )))
        } else if calls.len() > 1 && info["requires_separate_call"] == true {
            Err(Fault::invalid(
                "Call this tool on its own after reviewing the other results.",
            ))
        } else if spec.is_none() {
            let names = specs
                .iter()
                .filter_map(|s| s["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Err(Fault::invalid(format!(
                "There is no tool named '{name}'. Available: {}.",
                if names.is_empty() { "none" } else { &names }
            )))
        } else {
            async {
                if !enabled(config, name) {
                    return Err(Fault::invalid("That tool is unavailable."));
                }
                if private {
                    return Err(Fault::new(
                        "private",
                        "Remove protected data from the action.",
                    ));
                }
                validate(args, &spec.unwrap()["parameters"])?;
                if let Some(problem) = assessed.as_ref().and_then(|a| a.problem.clone()) {
                    return Err(problem);
                }
                phone::ready(&turn.session, turn.running().client.key(), name, args)?;
                let force = match name {
                    "research_web" => Source::web(config)?.server.approve_each_call,
                    _ => connected.is_some_and(|(_, force)| force),
                };
                let mail = crate::session::pim::prepare_mail(config, name, args).await?;
                let envelope = mail.as_ref().map(|prepared| prepared.approval());
                let (approval, reason) = match &envelope {
                    Some((title, detail)) => (title, Some(detail.as_str())),
                    None => (&label, assessed.as_ref().map(|a| a.reason.as_str())),
                };
                if let Err(e) =
                    permissions::check_with(turn, call, risk, approval, reason, force).await
                {
                    if matches!(e.code, "denied" | "nobody_to_ask") {
                        outcome = "declined";
                        denied = Some(label.clone());
                    }
                    if e.code == "nobody_to_ask" {
                        unasked = Some(e.message.clone());
                    }
                    return Err(e);
                }
                ran = true;
                if risk != "read" {
                    before = undo::newest();
                }
                let current = &turn.session.settings().value;
                if !enabled(current, name) {
                    return Err(Fault::denied("This tool has been switched off."));
                }
                // Only a type_text call approved as danger may type into a web page field.
                let marked;
                let args = if name == "type_text" && desktop_risk == Some("danger") {
                    let mut copy = args.clone();
                    copy[WEB_APPROVED] = true.into();
                    marked = copy;
                    &marked
                } else {
                    args
                };
                let mut scope = assessed
                    .as_ref()
                    .map_or_else(|| gate::Call::unassessed(call_id), |a| a.call(call_id));
                if risk != "read" {
                    scope.progress = Some(turn.progress.clone());
                }
                turn.running_call = Some(call_id.clone());
                let answer = gate::scope(scope, invoke(turn, name, args, mail)).await?;
                if search::private(&answer.text, current, &turn.session.token, false) {
                    return Err(Fault::new("private", "The result contains protected data."));
                }
                Ok(answer)
            }
            .await
        };
        let ok = result.is_ok();
        if ran {
            outcome = if ok { "done" } else { "failed" };
            if !ok {
                let _ = permissions::audit_for(call, risk, "failed", &turn.running().client, None);
            }
        }
        if !blocked {
            turn.repeats.last_ok = ok;
            if ok && info["allow_repeated_calls"] == true && risk == "read" {
                // Real status polls may continue; repeated failures still need a change.
                turn.repeats.count = 0;
            }
        }
        if ok && risk != "read" {
            turn.succeeded.insert(key);
        }
        if risk != "read" {
            turn.actions
                .push(json!({"name":name,"summary":label,"risk":risk,"outcome":outcome}));
        }
        let mut answer = result.unwrap_or_else(|e| Answer::from(e.message));
        if answer.text.is_empty() && ok {
            answer.text = "(no output)".into();
        }
        if turn.redact {
            answer.text = redaction::redact(&answer.text);
        }
        let mut ends = ok && info["ends_turn"] == true;
        if let Some(target) = answer.delegate.take() {
            next = Next::Delegate(target);
            ends = false;
        } else if ends && info["follows_answer"] == true && !turn.answered && !turn.asked_for_answer
        {
            turn.asked_for_answer = true;
            ends = false;
            answer.text.push_str(&format!(
                "\nThe user has the buttons but no answer yet. Write your answer to their request now; do not call {name} again."
            ));
        }
        let text = answer.text.chars().take(40_000).collect::<String>();
        turn.chat.messages.push(json!({"role":"tool","text":text,"tool_call_id":call_id,"private":info["private"]==true}));
        turn.running_call = None;
        let mut event = json!({"type":"tool_result","id":call_id,"name":name,"ok":ok,"text":text.chars().take(2000).collect::<String>()});
        if blocked {
            event["reason"] = if already_done {
                "already_done"
            } else {
                "repeated_call"
            }
            .into();
            event["repeat_count"] = turn.repeats.count.into();
        }
        if answer.show {
            event["show_text"] = true.into();
        }
        let shown = user_text.map(str::to_owned).or(answer.receipt.take());
        if let Some(shown) = shown {
            let shown = if turn.redact {
                redaction::redact(&shown)
            } else {
                shown
            };
            event["text"] = shown.chars().take(2000).collect::<String>().into();
            event["show_text"] = true.into();
        }
        if let Some(card) = answer.card.filter(|_| ok) {
            event["card"] = card;
        }
        if ok && risk != "read" {
            // A phone offers these for download (phone::fetch).
            let client = turn.running().client.key();
            let made: Vec<_> = undo::made_since(&before, name)
                .into_iter()
                .map(|path| json!({"path":path,"for":client}))
                .collect();
            if !made.is_empty() {
                event["made"] = made.into();
            }
        }
        turn.emit(event).await?;
        turn.progress.check()?;
        handed_back |= ends;
    }
    if let Some(step) = denied {
        let done = turn
            .actions
            .iter()
            .filter(|a| a["outcome"] == "done")
            .filter_map(|a| a["summary"].as_str())
            .collect::<Vec<_>>();
        let (so, nothing_ran) = match &unasked {
            Some(why) => (
                format!("{why} So"),
                format!("{why} The requested action did not run."),
            ),
            None => (
                "I stopped when approval was withheld, so".to_owned(),
                "I stopped when approval was withheld. The requested action did not run."
                    .to_owned(),
            ),
        };
        let message = if !done.is_empty() {
            format!(
                "{so} this step did not run: {step}. Already done in this request: {}.",
                done.join("; ")
            )
        } else if !turn.succeeded.is_empty() {
            format!(
                "{so} this step did not run: {step}. Earlier steps in this request were already done."
            )
        } else {
            nothing_ran
        };
        turn.chat
            .messages
            .push(json!({"role":"assistant","text":message}));
        turn.emit(json!({"type":"text_delta","text":message}))
            .await?;
        return Ok(Next::Finish("answered"));
    }
    if handed_back {
        return Ok(Next::Finish("answered"));
    }
    if only_warned_repeats {
        let message =
            "I stopped after the model kept requesting the same step without changing it.";
        turn.chat
            .messages
            .push(json!({"role":"assistant","text":message}));
        turn.emit(json!({"type":"text_delta","text":message}))
            .await?;
        return Ok(Next::Finish("no_answer"));
    }
    Ok(next)
}

/// Export only implemented built-in tools. Other programs cannot answer an
/// approval or reuse an interactive grant, even while that chat is open.
pub(in crate::session) async fn serve(
    session: std::sync::Arc<super::super::Session>,
    r: &super::super::api::Input,
) -> Result {
    let settings = session.settings();
    let config = &settings.value;
    if !config.agent.serve_tools {
        return Err(Fault::denied(
            "Lending tools to other programs is switched off in the assistant's settings.",
        ));
    }
    // The tools the reference lends (`tool_server_routes._lent_tools`): the
    // built-in tools that work without the daemon's settings, so not the
    // project folder, memory, routines, layouts, notes, calendar, contacts,
    // to-dos, Home Assistant, pictures, photo or document search, and not what only
    // the phone app does, such as its location and camera. Lent tools
    // are not filtered for a model, so application reads are included.
    let reader = Model {
        own_server: true,
        ..Default::default()
    };
    let mut specs = registry(config, &reader, false, false, &[]);
    specs.retain(|v| {
        let name = v["name"].as_str().unwrap_or_default();
        !matches!(
            name,
            "select_workspace"
                | "remember"
                | "recall"
                | "forget"
                | "list_layouts"
                | "save_layout"
                | "restore_layout"
                | "delete_layout"
                | "find_notes"
                | "add_note"
                | "make_picture"
                | "search_photos"
                | "search_documents"
        ) && !phone::app_only(name)
            && !super::super::routines::NAMES.contains(&name)
            && !super::super::pim::NAMES.contains(&name)
            && !super::super::tasks::NAMES.contains(&name)
            && !super::super::home::NAMES.contains(&name)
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
        .ok_or_else(|| Fault::missing(format!("there is no tool named {name}")))?;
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
    } else if super::super::controls::danger(name, &args) || escalated(config, name, &args).await {
        "danger"
    } else {
        CATALOG[name]["risk"].as_str().unwrap_or("danger")
    };
    let force = match name {
        "research_web" => Source::web(config)?.server.approve_each_call,
        _ => false,
    };
    let call = json!({"name":name,"arguments":args});
    if force || permissions::needs_approval(&config.approval_policy, risk) {
        permissions::audit(&call, risk, "refused for another program")?;
        return Ok(json!({"ok":true,"succeeded":false,"text":format!(
            "Refused: '{}' needs the user's approval ({}), which can only be given in the assistant's own bar.",
            assessed.as_ref().map_or_else(|| summary(name, &args), |a| a.summary.clone()),
            assessed.as_ref().map(|a| a.reason.as_str()).filter(|r| !r.is_empty()).unwrap_or(risk)
        )}));
    }
    permissions::audit(&call, risk, "ran for another program")?;
    let mut turn = Turn::external(session)?;
    let scope = assessed.map(|a| a.call(&Value::Null)).unwrap_or_default();
    let result = async {
        let mail = crate::session::pim::prepare_mail(config, name, &args).await?;
        gate::scope(scope, invoke(&mut turn, name, &args, mail)).await
    }
    .await;
    let (ok, text) = match result {
        Ok(answer) => (true, answer.text),
        Err(e) => (false, e.message),
    };
    if search::private(&text, config, &turn.session.token, true) {
        return Err(Fault::denied("The result contains private data."));
    }
    Ok(json!({"ok":true,"succeeded":ok,"text":text}))
}
