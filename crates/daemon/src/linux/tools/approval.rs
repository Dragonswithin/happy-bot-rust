//! Running a model's tool calls: risk for each call (catalog entry, per-call
//! classifiers, connected servers), the approval prompt with its summary,
//! journaling, cancellation and the events a turn emits (`dispatch`), and
//! the same path for programs the user lends tools to (`serve`).
use super::operations::invoke;
use super::*;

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
    super::super::pim::danger(name, args) || super::super::home::danger(c, name, args).await
}
pub(in crate::linux) async fn dispatch(
    turn: &mut Turn,
    specs: &[Value],
    calls: &[Value],
) -> Result<Next> {
    let mut next = Next::Continue;
    let mut denied = false;
    for call in calls {
        let name = call["name"].as_str().unwrap_or_default();
        // Bind "undo the latest" before displaying the prompt. A different
        // action can land in the journal while the person is deciding.
        let entry = (name == "undo_change")
            .then(|| {
                super::super::undo::target(call["arguments"]["id"].as_str().unwrap_or("")).ok()
            })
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
        } else if super::super::controls::danger(name, args)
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
pub(in crate::linux) async fn serve(
    session: std::sync::Arc<super::super::Session>,
    r: &super::super::api::Input,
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
    } else if super::super::controls::danger(name, &args) || escalated(config, name, &args).await {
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
