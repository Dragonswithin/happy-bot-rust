//! Synthetic provider checks. No model-supplied tool in these tests is ever run.
use super::super::provider;
use super::{Fault, Model, Result, Value, json};
use std::time::Instant;

/// A chat with the usual tools begins with about 14,000 tokens.
pub(super) const ROOM: u64 = 16 * 1024;

struct Timing {
    start: Instant,
    first: u64,
}
impl provider::Sink for Timing {
    async fn fragment(&mut self, event: Value) -> Result<()> {
        if self.first == 0
            && event["type"] == "text_delta"
            && event["text"].as_str().is_some_and(|t| !t.trim().is_empty())
        {
            self.first = elapsed(self.start)
        }
        Ok(())
    }
}
fn elapsed(t: Instant) -> u64 {
    (t.elapsed().as_millis() as u64).max(1)
}
fn prompt(question: &str) -> Vec<Value> {
    vec![
        json!({"role":"system","text":"This is a compatibility test. Follow the test request exactly and only use the specified test tools."}),
        json!({"role":"user","text":question}),
    ]
}
fn result(check: &str, status: &str, detail: &str) -> Value {
    json!({"check":check,"status":status,"detail":detail})
}
fn text(reply: &Value) -> &str {
    reply["text"].as_str().unwrap_or_default().trim()
}
fn calls(reply: &Value) -> impl Iterator<Item = &Value> {
    reply["tool_calls"].as_array().into_iter().flatten()
}
struct Test<'a> {
    name: &'a str,
    model: &'a Model,
}
impl Test<'_> {
    async fn ask(&self, messages: &[Value], tools: &[Value]) -> Result {
        let mut timing = Timing {
            start: Instant::now(),
            first: 0,
        };
        let reply = tokio::time::timeout(
            std::time::Duration::from_secs(90),
            provider::complete(self.name, self.model, messages, tools, &mut timing),
        )
        .await
        .map_err(|_| Fault::new("timeout", "The model took too long to answer the test."))??;
        let mut message = reply.message;
        message["reply_ms"] = elapsed(timing.start).into();
        message["first_text_ms"] = timing.first.into();
        message["input_tokens"] = reply.usage.input_tokens.into();
        if let Some(warning) = reply.warning {
            return Err(Fault::failed(warning));
        }
        Ok(message)
    }
    async fn check(
        &self,
        results: &mut Vec<Value>,
        label: &str,
        query: &[Value],
        tools: &[Value],
        success: impl FnOnce(&Value) -> bool,
        detail: (&str, &str),
    ) -> Option<Value> {
        match self.ask(query, tools).await {
            Ok(reply) => {
                results.push(if success(&reply) {
                    result(label, "pass", detail.0)
                } else {
                    result(label, "warn", detail.1)
                });
                Some(reply)
            }
            Err(e) => {
                results.push(result(label, "fail", &e.message));
                None
            }
        }
    }
}
pub(super) async fn ready(name: &str, model: &Model) -> Result {
    let tool = json!({"name":"confirm_ready","description":"Confirm that you are ready.","parameters":{"type":"object","properties":{},"required":[]}});
    let reply = Test { name, model }
        .ask(&prompt("Call confirm_ready now."), &[tool])
        .await?;
    Ok(
        json!({"ok":true,"name":name,"answers":true,"tools":calls(&reply).any(|c|c["name"]=="confirm_ready"),"reply":text(&reply).chars().take(200).collect::<String>()}),
    )
}
pub(super) async fn run(name: &str, model: &Model) -> (Value, Value) {
    let fixture = Test { name, model };
    let mut rows = vec![];
    let response = fixture
        .ask(&prompt("Reply with the word Ready."), &[])
        .await;
    let answer = match response {
        Err(e) => result("answers", "fail", &e.message),
        Ok(v) => {
            let mut row = if text(&v).is_empty() {
                result("answers", "fail", "The reply had no text.")
            } else if v["input_tokens"] == 0 && !model.private() {
                result("answers", "warn", "The model did not report token usage.")
            } else {
                result("answers", "pass", "The model answered.")
            };
            row["reply_ms"] = v["reply_ms"].clone();
            row["first_text_ms"] = v["first_text_ms"].clone();
            row
        }
    };
    rows.push(answer.clone());
    if answer["status"] != "fail" {
        let tools = [
            json!({"name":"get_weather","description":"Check weather for a city.","parameters":{"type":"object","required":["city"],"properties":{"city":{"type":"string"},"units":{"type":"object","properties":{"system":{"type":"string","enum":["metric","imperial"]}}}}}}),
            json!({"name":"get_time","description":"Get the current local time.","parameters":{"type":"object","properties":{"zone":{"type":"string"}},"required":["zone"]}}),
        ];
        let query =
            prompt("Call get_weather for Paris with units system metric. Do not answer yet.");
        let single = fixture
            .check(
                &mut rows,
                "tool_call",
                &query,
                &tools,
                |v| {
                    calls(v).any(|c| {
                        c["name"] == "get_weather"
                            && c["arguments"]["city"]
                                .as_str()
                                .is_some_and(|city| city.to_lowercase().contains("paris"))
                    })
                },
                (
                    "Called the requested tool.",
                    "Did not call the expected tool with the requested city.",
                ),
            )
            .await;
        fixture.check(&mut rows,"parallel_calls",&prompt("In one reply call get_weather for Paris and get_time for Asia/Tokyo. Do not answer yet."),&tools,|v|calls(v).count()==2&&["get_weather","get_time"].into_iter().all(|n|calls(v).any(|c|c["name"]==n)),("Made both calls together.","Did not call both tools together.")).await;
        let foreign = json!({"role":"assistant","text":"","tool_calls":[{"id":"call_from_another_ai","name":"get_weather","arguments":{"city":"Paris"}}]});
        for (label, msg) in [("tool_result", single), ("handover", Some(foreign))] {
            let Some(msg) = msg.filter(|m| calls(m).any(|c| c["name"] == "get_weather")) else {
                rows.push(result(label, "skip", "Needs a working tool call."));
                continue;
            };
            let mut messages = query.clone();
            messages.push(msg.clone());
            for c in calls(&msg) {
                messages.push(json!({"role":"tool","tool_call_id":c["id"],"text":if c["name"]=="get_weather"{"Paris, 17 degrees Celsius. Report 4242."}else{"Not needed."}}));
            }
            messages.push(json!({"role":"user","text":"Tell me the report number."}));
            fixture
                .check(
                    &mut rows,
                    label,
                    &messages,
                    &tools,
                    |v| text(v).contains("4242"),
                    ("Used the test result.", "Did not use the tool result."),
                )
                .await;
        }
        if model.vision {
            let mut sample = prompt("What color is this square? Answer with one word.");
            // The same solid red 32-pixel test square as the KDE compatibility check.
            sample[1]["content_images"] = json!([
                "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAAMUlEQVR4nGO4IyJCU8QwasFoEI2motF8MFpUjJamo/XBaJU52qoYbReNNh1Fhkg+AACdyxA9wZTPfgAAAABJRU5ErkJggg=="
            ]);
            fixture
                .check(
                    &mut rows,
                    "picture",
                    &sample,
                    &[],
                    |v| text(v).to_lowercase().contains("red"),
                    (
                        "Recognized the red square.",
                        "Did not recognize the test picture.",
                    ),
                )
                .await;
        } else {
            rows.push(result(
                "picture",
                "skip",
                "Vision is not enabled for this model.",
            ));
        }
    }
    let status = |key: &str| {
        rows.iter()
            .find(|v| v["check"] == key)
            .and_then(|v| v["status"].as_str())
            .unwrap_or("skip")
    };
    let tools = if status("tool_call") == "pass" && status("tool_result") == "pass" {
        "verified"
    } else if status("tool_call") == "skip" {
        "unknown"
    } else {
        "limited"
    };
    let profile = json!({"identity":[model.provider,model.base_url,model.model],"reply_ms":answer["reply_ms"].as_u64().unwrap_or(0),"first_text_ms":answer["first_text_ms"].as_u64().unwrap_or(0),"picture":status("picture"),"tools":tools,"answer_failed":status("answers")=="fail"});
    let passed = !rows.iter().any(|v| v["status"] == "fail");
    let notes = rows
        .iter()
        .filter(|v| v["status"] == "fail" || v["status"] == "warn")
        .filter_map(|v| v["detail"].as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let message = if notes.is_empty() {
        format!("{name} passed every check.")
    } else {
        format!("{name}. {notes}")
    };
    (
        json!({"ok":true,"name":name,"tools":status("tool_call")=="pass","results":rows,"message":message,"passed":passed}),
        profile,
    )
}

/// Add to the result of `run` whether the context that the server gives the model
/// holds a chat. The small requests of the other checks fit into any.
pub(super) fn judge_room(output: &mut Value, room: u64) {
    if room >= ROOM {
        return;
    }
    let detail = format!(
        "It answers, but the model server gives it only {room} tokens of context, too few for a chat with tools. Raise the context length to 32k (in Ollama's app under Settings), then test it again."
    );
    let name = output["name"].as_str().unwrap_or_default();
    output["message"] = format!("{name}. {detail}").into();
    output["passed"] = false.into();
    if let Some(rows) = output["results"].as_array_mut() {
        rows.push(result("context", "fail", &detail));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_context_fails_the_check() {
        let passed =
            json!({"name":"m","passed":true,"message":"m passed every check.","results":[]});
        let mut output = passed.clone();
        judge_room(&mut output, 32768);
        assert_eq!(output, passed);
        judge_room(&mut output, 4096);
        assert_eq!(output["passed"], false);
        assert!(
            output["message"]
                .as_str()
                .unwrap()
                .contains("only 4096 tokens")
        );
        assert_eq!(output["results"][0]["check"], "context");
    }
}
