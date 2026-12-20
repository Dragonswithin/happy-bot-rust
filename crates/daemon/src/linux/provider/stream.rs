use super::{Fault, Model, Reply, Result, Usage, Value, json, network};
use std::collections::BTreeMap;

const MAX_TOTAL: usize = 32 * 1024 * 1024;
const MAX_TEXT: usize = 2 * 1024 * 1024;
fn invalid() -> Fault {
    Fault::new(
        "provider",
        "The model returned an incomplete or invalid response. Check the provider type.",
    )
}
fn number(v: &Value) -> u64 {
    v.as_u64().unwrap_or_default().min(1_000_000_000)
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn echo(model: &Model, fields: Value) -> Value {
    json!(json!({"for":model.base_url,"fields":fields}).to_string())
}

#[derive(Default)]
struct Pending {
    id: String,
    name: String,
    args: String,
    extra: Value,
}
#[derive(Default)]
struct Stream {
    usage: Usage,
    text: String,
    reasoning: String,
    calls: BTreeMap<usize, Pending>,
    blocks: BTreeMap<usize, Value>,
    finished: bool,
    done: bool,
    truncated: bool,
    /// The provider's stop reason, as sent (`stop`, `end_turn`, `length`…).
    stop: String,
    thinking: bool,
}
impl Stream {
    fn item(&mut self, n: usize, v: &Value) {
        if v["type"] == "function_call" {
            let call = self.calls.entry(n).or_default();
            if let Some(id) = v["call_id"].as_str() {
                call.id = id.into();
            }
            if let Some(name) = v["name"].as_str() {
                call.name = name.into();
            }
            if let Some(args) = v["arguments"].as_str().filter(|a| !a.is_empty()) {
                call.args = args.into();
            }
        }
        self.blocks.insert(n, v.clone());
    }
    fn usage(&mut self, v: &Value) {
        if !v.is_object() {
            return;
        }
        let read = number(&v["cache_read_input_tokens"]);
        let write = number(&v["cache_creation_input_tokens"]);
        let count = |a: &str, b: &str| {
            v[a].as_u64()
                .or_else(|| v[b].as_u64())
                .filter(|n| *n <= 1_000_000_000)
        };
        if let Some(tokens) = count("input_tokens", "prompt_tokens") {
            self.usage.input_reported = true;
            self.usage.input_tokens = tokens + read + write;
            self.usage.cache_write_tokens = write.min(self.usage.input_tokens);
            self.usage.cache_read_tokens = read
                .max(number(&v["prompt_tokens_details"]["cached_tokens"]))
                .max(number(&v["input_tokens_details"]["cached_tokens"]))
                .min(self.usage.input_tokens - self.usage.cache_write_tokens);
        }
        if let Some(tokens) = count("completion_tokens", "output_tokens") {
            self.usage.output_reported = true;
            self.usage.output_tokens = self.usage.output_tokens.max(tokens);
        }
    }
    fn finish_reason(&mut self, reason: &Value) {
        if reason.as_str().is_some_and(|s| !s.is_empty()) {
            self.stop = text(reason).to_owned();
            self.truncated |= matches!(
                text(reason),
                "length" | "max_tokens" | "content_filter" | "max_output_tokens" | "incomplete"
            );
            self.finished = true;
        }
    }
    fn piece(&mut self, v: Value) -> Result<Option<Value>> {
        if !v.is_object() || !v["error"].is_null() {
            return Err(invalid());
        }
        let kind = text(&v["type"]);
        let index = v
            .get("index")
            .or_else(|| v.get("output_index"))
            .and_then(Value::as_u64)
            .map(|i| i as usize)
            .or_else(|| {
                v["item_id"].as_str().and_then(|id| {
                    self.blocks
                        .iter()
                        .find_map(|(i, b)| (b["id"] == id).then_some(*i))
                })
            })
            .unwrap_or_default();
        let mut delta = String::new();
        let mut thinking = false;
        match kind {
            "error" | "response.failed" => return Err(invalid()),
            "response.output_text.delta" | "response.refusal.delta" => {
                delta.push_str(text(&v["delta"]))
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                thinking = true
            }
            "response.function_call_arguments.delta" => self
                .calls
                .entry(index)
                .or_default()
                .args
                .push_str(text(&v["delta"])),
            "response.function_call_arguments.done" => {
                self.calls.entry(index).or_default().args = text(&v["arguments"]).into()
            }
            "response.output_item.added" | "response.output_item.done" => {
                self.item(index, &v["item"])
            }
            "response.completed" | "response.incomplete" | "response" => {
                let response = v.get("response").unwrap_or(&v);
                self.usage(&response["usage"]);
                if let Some(output) = response["output"]
                    .as_array()
                    .filter(|items| !items.is_empty())
                {
                    self.blocks.clear();
                    self.calls.clear();
                    for (i, item) in output.iter().enumerate() {
                        self.item(i, item);
                        if self.text.is_empty() && item["type"] == "message" {
                            for block in item["content"].as_array().into_iter().flatten() {
                                delta.push_str(text(&block["text"]));
                                delta.push_str(text(&block["refusal"]));
                            }
                        }
                    }
                }
                if kind == "response.incomplete" || response["status"] == "incomplete" {
                    self.truncated = true;
                    self.stop = match text(&response["incomplete_details"]["reason"]) {
                        "max_output_tokens" => "max_output_tokens",
                        "content_filter" => "content_filter",
                        _ => "incomplete",
                    }
                    .into();
                }
                self.finished = true;
                self.done = true;
            }
            "message_start" => self.usage(&v["message"]["usage"]),
            "content_block_start" => {
                let b = &v["content_block"];
                self.blocks.insert(index, b.clone());
                if b["type"] == "tool_use" {
                    let mut call = Pending {
                        id: text(&b["id"]).into(),
                        name: text(&b["name"]).into(),
                        ..Default::default()
                    };
                    if b["input"].as_object().is_some_and(|o| !o.is_empty()) {
                        call.args = b["input"].to_string();
                    }
                    self.calls.insert(index, call);
                } else if b["type"] == "text" {
                    delta.push_str(text(&b["text"]));
                }
            }
            "content_block_delta" => {
                let d = &v["delta"];
                if d["type"] == "input_json_delta" {
                    self.calls
                        .get_mut(&index)
                        .ok_or_else(invalid)?
                        .args
                        .push_str(text(&d["partial_json"]));
                } else {
                    let field = match text(&d["type"]) {
                        "text_delta" => {
                            delta.push_str(text(&d["text"]));
                            "text"
                        }
                        "thinking_delta" => {
                            thinking = true;
                            "thinking"
                        }
                        "signature_delta" => "signature",
                        _ => return Ok(None),
                    };
                    let block = self
                        .blocks
                        .get_mut(&index)
                        .filter(|v| v.is_object())
                        .ok_or_else(invalid)?;
                    if let Value::String(s) = &mut block[field] {
                        s.push_str(text(&d[field]));
                    } else {
                        block[field] = text(&d[field]).into();
                    }
                }
            }
            "message_delta" => {
                self.usage(&v["usage"]);
                self.finish_reason(&v["delta"]["stop_reason"]);
            }
            "message_stop" => {
                self.finished = true;
                self.done = true;
            }
            "message" => {
                self.usage(&v["usage"]);
                for (i, b) in v["content"].as_array().into_iter().flatten().enumerate() {
                    self.blocks.insert(i, b.clone());
                    if b["type"] == "tool_use" {
                        self.calls.insert(
                            i,
                            Pending {
                                id: text(&b["id"]).into(),
                                name: text(&b["name"]).into(),
                                args: b["input"].to_string(),
                                ..Default::default()
                            },
                        );
                    } else if b["type"] == "text" {
                        delta.push_str(text(&b["text"]));
                    }
                }
                self.finish_reason(&v["stop_reason"]);
                self.done = true;
            }
            _ => {
                self.usage(&v["usage"]);
                let choice = &v["choices"][0];
                let part = choice.get("delta").unwrap_or(&choice["message"]);
                self.finish_reason(&choice["finish_reason"]);
                delta.push_str(text(&part["content"]));
                delta.push_str(text(&part["refusal"]));
                if let Some(reason) = part["reasoning_content"].as_str() {
                    self.reasoning.push_str(reason);
                    thinking = true;
                }
                for (i, entry) in part["tool_calls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    let id = text(&entry["id"]);
                    let key = entry["index"]
                        .as_u64()
                        .map(|n| n as usize)
                        .unwrap_or_else(|| {
                            if id.is_empty() {
                                i
                            } else {
                                self.calls
                                    .iter()
                                    .find_map(|(n, c)| (c.id == id).then_some(*n))
                                    .unwrap_or(self.calls.len())
                            }
                        });
                    let call = self.calls.entry(key).or_default();
                    if !id.is_empty() {
                        call.id = id.into();
                    }
                    let function = &entry["function"];
                    call.name.push_str(text(&function["name"]));
                    if function["arguments"].is_object() {
                        call.args = function["arguments"].to_string()
                    } else {
                        call.args.push_str(text(&function["arguments"]))
                    }
                    if entry["extra_content"].is_object() {
                        call.extra = entry["extra_content"].clone();
                    }
                }
            }
        }
        if self.calls.len() > 64
            || self.blocks.len() > 512
            || self.text.len() + delta.len() > MAX_TEXT
        {
            return Err(invalid());
        }
        if !delta.is_empty() {
            self.text.push_str(&delta);
            Ok(Some(json!({"type":"text_delta","text":delta})))
        } else if thinking && !self.thinking {
            self.thinking = true;
            Ok(Some(json!({"type":"thinking"})))
        } else {
            Ok(None)
        }
    }
    fn reply(mut self, model: &Model) -> Result<Reply> {
        if !self.finished || (!self.calls.is_empty() && self.truncated) {
            return Err(invalid());
        }
        let mut message = json!({"role":"assistant","text":self.text});
        let mut calls = vec![];
        for (i, pending) in self.calls {
            if pending.name.is_empty() || pending.name.len() > 256 || pending.id.len() > 256 {
                return Err(invalid());
            }
            let id = if pending.id.is_empty() {
                format!("call_{i}")
            } else {
                pending.id
            };
            if calls.iter().any(|c: &Value| c["id"] == id) {
                return Err(invalid());
            }
            // Bad arguments go back to the model as the call's result
            // (`ToolCall.arguments_error`), not as a failed request.
            let (arguments, problem) = if pending.args.trim().is_empty() {
                (json!({}), String::new())
            } else {
                match serde_json::from_str::<Value>(&pending.args) {
                    Ok(v) if v.is_object() => (v, String::new()),
                    Ok(_) => (json!({}), "arguments must be a JSON object".to_owned()),
                    Err(e) => (json!({}), format!("arguments were not valid JSON ({e})")),
                }
            };
            let mut call = json!({"id":id,"name":pending.name,"arguments":arguments});
            if !problem.is_empty() {
                call["arguments_error"] = problem.into();
            }
            if !pending.extra.is_null() {
                call["echo"] = echo(model, json!({"extra_content":pending.extra}));
            }
            if model.provider == "anthropic"
                && let Some(block) = self.blocks.get_mut(&i).filter(|v| v["type"] == "tool_use")
            {
                block["input"] = arguments
            }
            calls.push(call);
        }
        if !calls.is_empty() {
            message["tool_calls"] = calls.into();
        }
        if !self.blocks.is_empty() {
            let key = if model.provider == "anthropic" {
                "content"
            } else {
                "output"
            };
            message["echo"] = echo(
                model,
                json!({(key):self.blocks.into_values().collect::<Vec<_>>()}),
            );
        } else if !self.reasoning.is_empty() {
            message["echo"] = echo(model, json!({"reasoning_content":self.reasoning}));
        }
        Ok(Reply {
            message,
            usage: self.usage,
            cost: None,
            warning: None,
            truncated: self.truncated,
            stop: self.stop,
        })
    }
}
async fn dispatch(
    stream: &mut Stream,
    data: &mut Vec<u8>,
    emit: &mut impl super::Sink,
) -> Result<()> {
    let bytes = data.trim_ascii();
    if bytes == b"[DONE]" {
        stream.done = true;
        stream.finished = true;
    } else if !bytes.is_empty() {
        let v: Value = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if let Some(event) = stream.piece(v)? {
            emit.fragment(event).await?;
        }
    }
    data.clear();
    Ok(())
}
pub(super) async fn consume(
    mut res: reqwest::Response,
    model: &Model,
    emit: &mut impl super::Sink,
) -> Result<Reply> {
    let mut stream = Stream::default();
    let mut event = Vec::new();
    let mut line = Vec::new();
    let mut total = 0;
    if res
        .headers()
        .get("content-type")
        .is_some_and(|v| v.as_bytes().starts_with(b"application/json"))
    {
        event = network::read(res, MAX_TOTAL).await?;
        dispatch(&mut stream, &mut event, emit).await?;
    } else {
        while let Some(chunk) = res.chunk().await.map_err(network::unreachable)? {
            total += chunk.len();
            if total > MAX_TOTAL {
                return Err(invalid());
            }
            for piece in chunk.split_inclusive(|&b| b == b'\n') {
                line.extend_from_slice(piece);
                if !line.ends_with(b"\n") {
                    continue;
                }
                let bytes = line.trim_ascii();
                if bytes.is_empty() {
                    dispatch(&mut stream, &mut event, emit).await?;
                    if stream.done {
                        return stream.reply(model);
                    }
                } else if let Some(raw) = bytes.strip_prefix(b"data:") {
                    if !event.is_empty() {
                        event.push(b'\n');
                    }
                    event.extend_from_slice(raw);
                } else if bytes.starts_with(b"{") {
                    event.extend_from_slice(bytes);
                    dispatch(&mut stream, &mut event, emit).await?;
                }
                line.clear();
            }
        }
        if !line.is_empty() {
            let raw = line.trim_ascii();
            event.extend_from_slice(raw.strip_prefix(b"data:").unwrap_or(raw));
        }
        dispatch(&mut stream, &mut event, emit).await?;
    }
    stream.reply(model)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn model(provider: &str) -> Model {
        Model {
            provider: provider.into(),
            base_url: "http://localhost:7777/v1".into(),
            ..Default::default()
        }
    }
    #[test]
    fn incomplete_text_retains_its_reason_and_never_authorizes_a_call() {
        for (provider, event, reason) in [
            (
                "openai_compatible",
                json!({"choices":[{"message":{"content":"partial"},"finish_reason":"length"}]}),
                "length",
            ),
            (
                "anthropic",
                json!({"type":"message","content":[{"type":"text","text":"partial"}],"stop_reason":"max_tokens"}),
                "max_tokens",
            ),
            (
                "openai_responses",
                json!({"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"},"output":[{"type":"message","content":[{"text":"partial"}]}]}}),
                "max_output_tokens",
            ),
            (
                "openai_responses",
                json!({"type":"response","status":"incomplete","output":[{"type":"message","content":[{"text":"partial"}]}]}),
                "incomplete",
            ),
        ] {
            let mut stream = Stream::default();
            stream.piece(event).unwrap();
            let reply = stream.reply(&model(provider)).unwrap();
            assert!(reply.truncated);
            assert_eq!(reply.stop, reason);
            assert_eq!(reply.message["text"], "partial");
        }
        let mut stream = Stream::default();
        stream.piece(json!({"choices":[{"message":{"tool_calls":[{"id":"a","function":{"name":"remember","arguments":{}}}]},"finish_reason":"content_filter"}]})).unwrap();
        assert!(stream.reply(&model("openai_compatible")).is_err());
    }
    #[test]
    fn interleaved_functions_need_valid_complete_arguments_and_finish() {
        let mut s = Stream::default();
        let first = json!({"choices":[{"delta":{"tool_calls":[{"id":"a","index":0,"function":{"name":"current_time","arguments":"{"}},{"id":"b","index":1,"function":{"name":"remember","arguments":{"fact":"teal"}}}]}}]});
        s.piece(first.clone()).unwrap();
        let m = model("openai_compatible");
        assert!(s.reply(&m).is_err());
        let mut s = Stream::default();
        s.piece(first).unwrap();
        s.piece(json!({"choices":[{"finish_reason":"tool_calls","delta":{"tool_calls":[{"index":0,"function":{"arguments":"}"}}]}}]})).unwrap();
        let reply = s.reply(&m).unwrap();
        assert_eq!(reply.message["tool_calls"][1]["arguments"]["fact"], "teal");
        assert_eq!(reply.message["tool_calls"][0]["arguments"], json!({}));
    }
    #[test]
    fn signed_messages_round_trip_only_to_the_source() {
        let mut s = Stream::default();
        let m = model("anthropic");
        for e in [
            json!({"type":"message_start","message":{"usage":{"input_tokens":10,"cache_read_input_tokens":8,"cache_creation_input_tokens":2}}}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig-marker"}}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"tool","name":"calculate","input":{}}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"expression\":\"2*2\"}"}}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":5}}),
            json!({"type":"message_stop"}),
        ] {
            s.piece(e).unwrap();
        }
        let reply = s.reply(&m).unwrap();
        assert_eq!(reply.usage.input_tokens, 20);
        assert_eq!(reply.usage.output_tokens, 5);
        assert_eq!(
            reply.message["tool_calls"][0]["arguments"]["expression"],
            "2*2"
        );
        let messages = [reply.message];
        assert!(
            super::super::body::build(&m, &messages, &[])
                .to_string()
                .contains("sig-marker")
        );
        let mut other = m.clone();
        other.base_url = "http://localhost:1234/v1".into();
        assert!(
            !super::super::body::build(&other, &messages, &[])
                .to_string()
                .contains("sig-marker")
        );
    }
    #[test]
    fn responses_finish_never_duplicates_text_or_function_calls() {
        let mut s = Stream::default();
        let mut item = json!({"type":"function_call","id":"item","call_id":"tool","name":"current_time","arguments":""});
        s.piece(json!({"type":"response.output_item.added","output_index":1,"item":item}))
            .unwrap();
        s.piece(
            json!({"type":"response.function_call_arguments.delta","item_id":"item","delta":"{}"}),
        )
        .unwrap();
        s.piece(json!({"type":"response.output_text.delta","delta":"Hello"}))
            .unwrap();
        item["arguments"] = "{}".into();
        s.piece(json!({"type":"response.completed","response":{"output":[{"type":"message","content":[{"type":"output_text","text":"Hello"}]},item],"usage":{"input_tokens":20,"input_tokens_details":{"cached_tokens":10}}}})).unwrap();
        let r = s.reply(&model("openai_responses")).unwrap();
        assert_eq!(r.message["text"], "Hello");
        assert_eq!(r.usage.cache_read_tokens, 10);
        assert_eq!(r.message["tool_calls"].as_array().unwrap().len(), 1);
    }
}
