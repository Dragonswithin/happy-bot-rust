//! Convert the archive's neutral messages into a single provider request.
//! Provider-specific continuation data can only return to the same base URL.
use super::{Model, Value, json};
fn echo(message: &Value, m: &Model) -> Value {
    let Ok(data) = serde_json::from_str::<Value>(message["echo"].as_str().unwrap_or_default())
    else {
        return Value::Null;
    };
    if data["for"] == m.base_url {
        data["fields"].clone()
    } else {
        Value::Null
    }
}
fn images(message: &Value) -> impl Iterator<Item = &str> {
    // Only this turn's explicit, verified attachment previews populate this field.
    message["content_images"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}
fn calls(message: &Value) -> impl Iterator<Item = &Value> {
    message["tool_calls"].as_array().into_iter().flatten()
}
fn chat(m: &Model, messages: &[Value], tools: &[Value]) -> Value {
    let mut rows = vec![];
    for msg in messages {
        let mut row = json!({"role":msg["role"],"content":msg["text"]});
        if msg["role"] == "user" && images(msg).next().is_some() {
            let mut content = vec![json!({"type":"text","text":msg["text"]})];
            content.extend(
                images(msg).map(|image| json!({"type":"image_url","image_url":{"url":image}})),
            );
            row["content"] = content.into();
        }
        if msg["role"] == "tool" {
            row["tool_call_id"] = msg["tool_call_id"].clone();
        }
        if msg["role"] == "assistant" {
            let reasoning = echo(msg, m)["reasoning_content"].take();
            if reasoning.is_string() {
                row["reasoning_content"] = reasoning;
            }
            if calls(msg).next().is_some() {
                row["tool_calls"]=Value::Array(calls(msg).map(|call|{
                    let mut payload=json!({"id":call["id"],"type":"function","function":{"name":call["name"],"arguments":call["arguments"].to_string()}});
                    if let Some(extra)=echo(call,m).get("extra_content"){payload["extra_content"]=extra.clone();}
                    payload
                }).collect());
            }
        }
        rows.push(row);
    }
    let mut body = json!({"model":m.model,"messages":rows,"stream":true,"stream_options":{"include_usage":true}});
    if !tools.is_empty() {
        body["tools"] = Value::Array(
            tools
                .iter()
                .map(|tool| json!({"type":"function","function":tool}))
                .collect(),
        );
    }
    if !m.thinking.is_empty() {
        body["reasoning_effort"] = if m.thinking == "off" {
            "none"
        } else {
            &m.thinking
        }
        .into();
        if m.thinking == "off" && m.private() {
            body["chat_template_kwargs"] = json!({"enable_thinking":false});
        }
    }
    if m.max_reply_tokens > 0 {
        body["max_tokens"] = m.max_reply_tokens.into();
    }
    body
}
fn responses(m: &Model, messages: &[Value], tools: &[Value]) -> Value {
    let mut items = vec![];
    let mut instructions = Vec::new();
    for msg in messages {
        match msg["role"].as_str().unwrap_or_default(){
            "system" if items.is_empty()=>instructions.push(msg["text"].as_str().unwrap_or_default()),
            "tool"=>items.push(json!({"type":"function_call_output","call_id":msg["tool_call_id"],"output":msg["text"]})),
            "assistant"=>{
                if let Some(output)=echo(msg,m)["output"].as_array().filter(|v|!v.is_empty()){
                    items.extend(output.iter().cloned());continue;
                }
                if msg["text"]!=""{items.push(json!({"role":"assistant","content":msg["text"]}));}
                for call in calls(msg){
                    items.push(json!({"type":"function_call","call_id":call["id"],"name":call["name"],"arguments":call["arguments"].to_string()}));
                }
            }
            _=>{
                let mut content=msg["text"].clone();
                if images(msg).next().is_some(){
                    let mut parts=vec![json!({"type":"input_text","text":msg["text"]})];
                    parts.extend(images(msg).map(|url|json!({"type":"input_image","image_url":url})));
                    content=parts.into();
                }
                items.push(json!({"role":msg["role"],"content":content}));
            }
        }
    }
    let mut body = json!({"model":m.model,"input":items,"store":false,"stream":true,"instructions":instructions.join("\n\n")});
    if !tools.is_empty() {
        body["tools"] = Value::Array(
            tools
                .iter()
                .cloned()
                .map(|mut spec| {
                    spec["type"] = "function".into();
                    spec["strict"] = false.into();
                    spec
                })
                .collect(),
        );
    }
    if !m.thinking.is_empty() {
        body["reasoning"] = json!({"effort":if m.thinking=="off" {"none"} else {&m.thinking}});
    }
    if m.max_reply_tokens > 0 {
        body["max_output_tokens"] = m.max_reply_tokens.into()
    }
    body
}
fn anthropic(m: &Model, messages: &[Value], tools: &[Value]) -> Value {
    let mut system = vec![];
    let mut rows: Vec<Value> = vec![];
    for msg in messages {
        let role = msg["role"].as_str().unwrap_or_default();
        if role == "system" {
            system.push(msg["text"].as_str().unwrap_or_default());
            continue;
        }
        let mut parts = vec![];
        if role == "tool" {
            parts.push(json!({"type":"tool_result","tool_use_id":msg["tool_call_id"],"content":msg["text"]}));
        } else if let Some(blocks) = echo(msg, m)["content"]
            .as_array()
            .filter(|v| !v.is_empty() && role == "assistant")
        {
            parts.extend(blocks.iter().cloned());
        } else {
            for url in images(msg) {
                if let Some((mime, bytes)) = url
                    .strip_prefix("data:")
                    .and_then(|u| u.split_once(";base64,"))
                {
                    parts.push(json!({"type":"image","source":{"type":"base64","media_type":mime,"data":bytes}}));
                }
            }
            if msg["text"] != "" {
                parts.push(json!({"type":"text","text":msg["text"]}))
            }
            for call in calls(msg) {
                parts.push(json!({"type":"tool_use","id":call["id"],"name":call["name"],"input":call["arguments"]}));
            }
        }
        if parts.is_empty() {
            continue;
        }
        let role = if role == "assistant" {
            "assistant"
        } else {
            "user"
        };
        if let Some(last) = rows.last_mut().filter(|last| last["role"] == role) {
            last["content"]
                .as_array_mut()
                .expect("blocks")
                .extend(parts);
        } else {
            rows.push(json!({"role":role,"content":parts}))
        }
    }
    let mut body = json!({"model":m.model,"messages":rows,"stream":true,"max_tokens":if m.max_reply_tokens>0{m.max_reply_tokens}else{64000},
        "cache_control":{"type":"ephemeral"},"thinking":{"type":"adaptive","block_binding":{"prefix_mismatch_behavior":"drop_block"}}});
    if !system.is_empty() {
        body["system"] = json!([{"type":"text","text":system.join("\n\n"),"cache_control":{"type":"ephemeral"}}]);
    }
    if !tools.is_empty() {
        let mut specs=tools.iter().map(|t|json!({"name":t["name"],"description":t["description"],"input_schema":t["parameters"]})).collect::<Vec<_>>();
        specs.last_mut().expect("tool")["cache_control"] = json!({"type":"ephemeral"});
        body["tools"] = specs.into();
    }
    if !m.thinking.is_empty() {
        body["output_config"] = json!({"effort":if m.thinking=="off"{"low"}else{&m.thinking}});
    }
    body
}
pub(super) fn build(m: &Model, messages: &[Value], tools: &[Value]) -> Value {
    match m.provider.as_str() {
        "anthropic" => anthropic(m, messages, tools),
        "openai_responses" => responses(m, messages, tools),
        _ => chat(m, messages, tools),
    }
}
