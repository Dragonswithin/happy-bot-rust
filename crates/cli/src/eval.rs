//! `happy-bot eval`: a quick, safe check of how well a model drives the
//! assistant, ported from the reference `evaluation.py`.
//!
//! Each scenario is an everyday request with the tools a good answer must
//! use (any one of them) and, optionally, a digit the answer must contain.
//! Requests go to the session daemon as ephemeral dry runs, so only look-up
//! tools are offered and nothing on the computer changes. The configured
//! file search role counts under its bridged `<server>__<tool>` name, as the
//! daemon offers it (`tools::Connected`). Report tool selection separately.
//! A pass requires the matching tool to succeed and an answer to finish.
use super::client::{Client, Result};
use serde_json::{Value, json};
use std::time::Instant;

struct Scenario {
    request: &'static str,
    tools: &'static [&'static str],
    digit: bool,
}
const FILE_SEARCH: &str = "__file_search__";
/// A server tool's model-visible name (`mcp_bridge.bridged_name`).
fn bridged(server: &str, tool: &str) -> String {
    format!("{server}__{tool}")
        .chars()
        .take(64)
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}
const SCENARIOS: &[Scenario] = &[
    Scenario {
        request: "What time is it?",
        tools: &["current_time"],
        digit: true,
    },
    Scenario {
        request: "What is on my clipboard?",
        tools: &["clipboard_text", "clipboard_history"],
        digit: false,
    },
    Scenario {
        request: "Which window am I working in?",
        tools: &["active_window", "list_windows"],
        digit: false,
    },
    Scenario {
        request: "How full is my main disk?",
        tools: &["disk_usage", "list_drives", "run_command", "system_info"],
        digit: false,
    },
    Scenario {
        request: "Which files did I use most recently?",
        tools: &["recent_files"],
        digit: false,
    },
    Scenario {
        request: "Is anything playing music right now?",
        tools: &["now_playing"],
        digit: false,
    },
    Scenario {
        request: "Find documents about the roadmap on my computer.",
        tools: &[FILE_SEARCH, "find_files", "list_directory"],
        digit: false,
    },
    Scenario {
        request: "What did you change on my computer today?",
        tools: &["recent_activity"],
        digit: false,
    },
];

/// Only a successful result for an expected, outstanding call counts.
fn judge(s: &Scenario, file_search: &str, events: &[Value], seconds: f64) -> Value {
    let expected: Vec<&str> = s
        .tools
        .iter()
        .map(|t| if *t == FILE_SEARCH { file_search } else { t })
        .filter(|t| !t.is_empty())
        .collect();
    let mut tools = vec![];
    let mut pending = std::collections::HashMap::new();
    let mut succeeded = false;
    let mut text = String::new();
    let mut problem = String::new();
    for e in events {
        match e["type"].as_str() {
            Some("tool_call") => {
                let name = e["name"].as_str().unwrap_or_default();
                tools.push(name);
                if let Some(id) = e["id"].as_str().filter(|id| !id.is_empty()) {
                    pending.insert(id, name);
                }
            }
            Some("tool_result") => {
                if let Some(name) = e["id"].as_str().and_then(|id| pending.remove(id))
                    && expected.contains(&name)
                    && e["name"] == name
                    && e["ok"] == true
                {
                    succeeded = true;
                    text.clear();
                }
            }
            Some("text_delta") => text.push_str(e["text"].as_str().unwrap_or_default()),
            Some("error") => problem = e["message"].as_str().unwrap_or("error").to_owned(),
            _ => {}
        }
    }
    let selected = tools.iter().any(|t| expected.contains(t));
    if problem.is_empty() && !selected {
        let mut names = expected.clone();
        names.sort();
        problem = format!("did not use {}", names.join(" or "));
    }
    if problem.is_empty() && !succeeded {
        problem = "no successful result from the expected tool".into();
    }
    if problem.is_empty()
        && !events.last().is_some_and(|e| {
            e["type"] == "done" && e["stop"] == "answered" && e["incomplete"] != true
        })
    {
        problem = "the model did not finish the answer".into();
    }
    if problem.is_empty() && s.digit && !text.chars().any(|c| c.is_ascii_digit()) {
        problem = "the answer did not contain what was expected".into();
    }
    if problem.is_empty() && text.trim().is_empty() {
        problem = "no answer".into();
    }
    json!({"request":s.request,"passed":problem.is_empty(),"selected":selected,"tools":tools,
        "seconds":(seconds*10.).round()/10.,"problem":problem})
}

pub fn run(client: &Client, args: &[String]) -> Result<bool> {
    let model = match args {
        [] => String::new(),
        [flag, name] if flag == "--model" => name.clone(),
        _ => return Err("usage: happy-bot eval [--model NAME]".into()),
    };
    let settings = client.request("GET", "/settings", &Value::Null)?;
    let role = &settings["settings"]["roles"]["file_search"];
    let file_search = if role.is_object() {
        bridged(
            role["server"].as_str().unwrap_or_default(),
            role["tool"].as_str().unwrap_or_default(),
        )
    } else {
        String::new()
    };
    let file_search = file_search.as_str();
    let mut passed = 0;
    let mut selected = 0;
    for s in SCENARIOS {
        let started = Instant::now();
        let mut events = vec![];
        let body = json!({"message":s.request,"dry_run":true,"model":model,"ephemeral":true});
        if let Err(e) = client.ask(&body, |event| {
            if event["type"] == "approval_required" {
                checked_denial(client, &event["id"])?;
            }
            events.push(event.clone());
            Ok(())
        }) {
            events.push(json!({"type":"error","message":e.to_string()}));
        }
        let item = judge(s, file_search, &events, started.elapsed().as_secs_f64());
        let tools: Vec<&str> = item["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let used = if tools.is_empty() {
            "no tools".to_owned()
        } else {
            tools.join(", ")
        };
        let ok = item["passed"] == true;
        passed += usize::from(ok);
        selected += usize::from(item["selected"] == true);
        let problem = item["problem"].as_str().unwrap_or_default();
        println!(
            "{} {:>5}s  {}  [{used}]{}",
            if ok { "pass" } else { "FAIL" },
            item["seconds"],
            s.request,
            if problem.is_empty() {
                String::new()
            } else {
                format!("  {problem}")
            }
        );
    }
    println!(
        "{selected} of {} selected an expected tool",
        SCENARIOS.len()
    );
    println!("{passed} of {} passed", SCENARIOS.len());
    Ok(passed == SCENARIOS.len())
}

fn checked_denial(client: &Client, id: &Value) -> Result<()> {
    let response = client.request("POST", "/approve", &json!({"id":id,"decision":"deny"}))?;
    if response["ok"] != true {
        return Err("Could not decline the evaluation tool request.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stream(name: &str) -> Vec<Value> {
        vec![
            json!({"type":"tool_call","id":"call","name":name}),
            json!({"type":"tool_result","id":"call","name":name,"ok":true}),
            json!({"type":"text_delta","text":"The result is 42."}),
            json!({"type":"done","stop":"answered"}),
        ]
    }
    #[test]
    fn all_scenarios_require_a_successful_tool_and_finished_answer() {
        for scenario in SCENARIOS {
            let role = "files__find_files";
            let name = if scenario.tools[0] == FILE_SEARCH {
                role
            } else {
                scenario.tools[0]
            };
            let events = stream(name);
            let ok = judge(scenario, role, &events, 1.04);
            assert_eq!(ok["passed"], true, "{ok}");
            assert_eq!(ok["selected"], true);
            assert_eq!(ok["seconds"], 1.0);
            for (index, key, value) in [
                (1, "ok", json!(false)),
                (1, "id", json!("unrelated")),
                (1, "name", json!("other")),
                (2, "text", json!("")),
                (3, "stop", json!("cancelled")),
                (3, "stop", json!("no_answer")),
                (3, "stop", json!("length")),
            ] {
                let mut failed = events.clone();
                failed[index][key] = value;
                let result = judge(scenario, role, &failed, 1.);
                assert_eq!(result["selected"], true);
                assert_eq!(result["passed"], false, "{result}");
            }
            assert_eq!(judge(scenario, role, &events[..3], 0.)["passed"], false);
        }
    }
    #[test]
    fn missing_or_insufficient_evidence_is_explained() {
        let mut events = stream("current_time");
        events[2]["text"] = json!("noon");
        let time = judge(&SCENARIOS[0], "", &events, 1.);
        assert_eq!(
            time["problem"],
            "the answer did not contain what was expected"
        );
        let named = judge(&SCENARIOS[6], "", &events, 0.);
        assert_eq!(named["selected"], false);
        assert_eq!(named["problem"], "did not use find_files or list_directory");
    }
}
