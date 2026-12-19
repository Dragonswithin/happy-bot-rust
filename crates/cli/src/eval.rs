//! `happy-bot eval`: a quick, safe check of how well a model drives the
//! assistant, ported from the reference `evaluation.py`.
//!
//! Each scenario is an everyday request with the tools a good answer must
//! use (any one of them) and, optionally, a digit the answer must contain.
//! Requests go to the session daemon as ephemeral dry runs, so only look-up
//! tools are offered and nothing on the computer changes. The configured
//! file search role counts under its bridged `<server>__<tool>` name, as the
//! daemon offers it (`tools::Connected`). Output lines and the exit status
//! match the reference: failure when any scenario fails.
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

/// One scenario's outcome: `{request, passed, tools, seconds, problem}`.
fn judge(s: &Scenario, file_search: &str, events: &[Value], seconds: f64) -> Value {
    let expected: Vec<&str> = s
        .tools
        .iter()
        .map(|t| if *t == FILE_SEARCH { file_search } else { t })
        .filter(|t| !t.is_empty())
        .collect();
    let mut tools = vec![];
    let mut text = String::new();
    let mut problem = String::new();
    for e in events {
        match e["type"].as_str() {
            Some("tool_call") => tools.push(e["name"].as_str().unwrap_or_default().to_owned()),
            Some("text_delta") => text.push_str(e["text"].as_str().unwrap_or_default()),
            Some("error") => problem = e["message"].as_str().unwrap_or("error").to_owned(),
            _ => {}
        }
    }
    if problem.is_empty() && !tools.iter().any(|t| expected.contains(&t.as_str())) {
        let mut names = expected.clone();
        names.sort();
        problem = format!("did not use {}", names.join(" or "));
    }
    if problem.is_empty() && s.digit && !text.chars().any(|c| c.is_ascii_digit()) {
        problem = "the answer did not contain what was expected".into();
    }
    if problem.is_empty() && text.trim().is_empty() {
        problem = "no answer".into();
    }
    json!({"request":s.request,"passed":problem.is_empty(),"tools":tools,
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
    for s in SCENARIOS {
        let started = Instant::now();
        let mut events = vec![];
        let body = json!({"message":s.request,"dry_run":true,"model":model,"ephemeral":true});
        if let Err(e) = client.ask(&body, |event| {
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
    println!("{passed} of {} passed", SCENARIOS.len());
    Ok(passed == SCENARIOS.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn judges_like_the_reference() {
        let time = &SCENARIOS[0];
        let ok = judge(
            time,
            "",
            &[
                json!({"type":"tool_call","name":"current_time"}),
                json!({"type":"text_delta","text":"It is 10:42."}),
            ],
            1.04,
        );
        assert_eq!(ok["passed"], true);
        assert_eq!(ok["seconds"], 1.0);
        let none = judge(time, "", &[json!({"type":"text_delta","text":"noon"})], 0.);
        assert_eq!(none["problem"], "did not use current_time");
        let digits = judge(
            time,
            "",
            &[
                json!({"type":"tool_call","name":"current_time"}),
                json!({"type":"text_delta","text":"noon"}),
            ],
            0.,
        );
        assert_eq!(
            digits["problem"],
            "the answer did not contain what was expected"
        );
        let files = &SCENARIOS[6];
        let named = judge(files, "", &[], 0.);
        assert_eq!(named["problem"], "did not use find_files or list_directory");
        let searched = judge(
            files,
            "files__find_files",
            &[
                json!({"type":"tool_call","name":"files__find_files"}),
                json!({"type":"text_delta","text":"Found it."}),
            ],
            0.,
        );
        assert_eq!(searched["passed"], true);
    }
}
