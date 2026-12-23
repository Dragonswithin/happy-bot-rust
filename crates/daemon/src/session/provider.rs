//! Streaming model adapters. An incomplete stream never authorizes a tool call.
mod body;
mod stream;
use super::{
    api::{Fault, Result},
    network,
};
use happy_bot_core::schema::Model;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone, Copy, Default, serde::Serialize)]
pub(super) struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    #[serde(skip)]
    pub input_reported: bool,
    #[serde(skip)]
    pub output_reported: bool,
}
impl std::ops::AddAssign for Usage {
    fn add_assign(&mut self, other: Self) {
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_read_tokens += other.cache_read_tokens;
        self.cache_write_tokens += other.cache_write_tokens;
    }
}
pub(super) struct Reply {
    pub message: Value,
    pub usage: Usage,
    pub cost: Option<f64>,
    pub warning: Option<&'static str>,
    pub truncated: bool,
    /// The provider's stop reason; empty when it sent none.
    pub stop: String,
}

fn request(
    model: &Model,
    method: reqwest::Method,
    path: &str,
    deadline: Duration,
) -> Result<reqwest::RequestBuilder> {
    let base = network::endpoint(&model.base_url)?;
    if base.query().is_some() {
        return Err(Fault::invalid("Use the API root without a query string."));
    }
    let url = network::endpoint(&format!("{}/{path}", model.base_url.trim_end_matches('/')))?;
    if base.origin() != url.origin() {
        return Err(Fault::invalid("Unexpected service address."));
    }
    let client = network::client(&url, deadline)?;
    let mut builder = client.request(method, url);
    let headers = network::headers(&model.headers)?;
    if model.provider == "anthropic" {
        if !headers.contains_key("anthropic-version") {
            builder = builder.header("anthropic-version", "2026-10-21");
        }
        if !model.api_key.is_empty() && !headers.contains_key("x-api-key") {
            builder = builder.header("x-api-key", &model.api_key);
        }
    } else if !model.api_key.is_empty() && !headers.contains_key("authorization") {
        builder = builder.bearer_auth(&model.api_key);
    }
    Ok(builder.headers(headers))
}
pub(super) async fn list(model: &Model) -> Result {
    let response = request(
        model,
        reqwest::Method::GET,
        "models",
        Duration::from_secs(10),
    )?
    .send()
    .await
    .map_err(network::unreachable)?;
    let bytes = network::read(response, 4 * 1024 * 1024).await?;
    let v: Value =
        serde_json::from_slice(&bytes).map_err(|_| Fault::failed("Expected a model list."))?;
    let rows = v
        .get("data")
        .or_else(|| v.get("models"))
        .unwrap_or(&v)
        .as_array()
        .ok_or_else(|| {
            Fault::failed("This service cannot list its models. Enter the model ID manually.")
        })?;
    let items = rows
        .iter()
        .filter_map(|r| {
            let id = r
                .get("id")
                .or_else(|| r.get("name"))
                .unwrap_or(r)
                .as_str()?
                .trim();
            if id.is_empty() || id.len() > 512 {
                return None;
            }
            let window = [
                "context_window",
                "context_length",
                "n_ctx",
                "max_context_length",
                "max_input_tokens",
            ]
            .iter()
            .find_map(|&k| r[k].as_u64())
            .unwrap_or_default();
            Some(json!({"id":id,"context_window":window}))
        })
        .take(5000)
        .collect::<Vec<_>>();
    Ok(json!({"ok":true,"models":items}))
}
fn simplify(body: &mut Value) -> bool {
    for key in [
        "chat_template_kwargs",
        "reasoning_effort",
        "stream_options",
        "reasoning",
        "thinking",
        "output_config",
        "cache_control",
    ] {
        if body.as_object_mut().expect("request").remove(key).is_some() {
            if key == "cache_control" {
                for field in ["tools", "system"] {
                    for item in body
                        .get_mut(field)
                        .and_then(Value::as_array_mut)
                        .into_iter()
                        .flatten()
                    {
                        if let Some(map) = item.as_object_mut() {
                            map.remove(key);
                        }
                    }
                }
            }
            return true;
        }
    }
    false
}
pub(super) trait Sink: Send {
    fn fragment(&mut self, event: Value) -> impl std::future::Future<Output = Result<()>> + Send;
}
impl Sink for () {
    async fn fragment(&mut self, _event: Value) -> Result<()> {
        Ok(())
    }
}
/// One request whose reply must hold an answer or valid tool calls.
pub(super) async fn complete(
    name: &str,
    model: &Model,
    messages: &[Value],
    tools: &[Value],
    emit: &mut impl Sink,
) -> Result<Reply> {
    let reply = converse(name, model, messages, tools, emit).await?;
    let calls = reply.message["tool_calls"].as_array();
    if calls.is_some_and(|c| c.iter().any(|c| c.get("arguments_error").is_some())) {
        return Err(Fault::invalid("The model supplied invalid tool arguments."));
    }
    if calls.is_none() && reply.message["text"].as_str().is_none_or(str::is_empty) {
        return Err(Fault::failed(
            "The model returned no answer. Try another model or adjust its reply limit.",
        ));
    }
    Ok(reply)
}
/// The beginning of what a service says about a request that it refused.
async fn refusal(mut res: reqwest::Response) -> String {
    let mut out = Vec::new();
    while let Ok(Some(chunk)) = res.chunk().await {
        out.extend_from_slice(&chunk);
        if out.len() > 16 * 1024 {
            break;
        }
    }
    String::from_utf8_lossy(&out).to_lowercase()
}
/// Whether the words mean that the request does not fit the model's context, as
/// Ollama, llama.cpp, LM Studio and the hosted services put it.
fn no_room(refusal: &str) -> bool {
    [
        "longer than the context length",
        "exceeds the available context",
        "maximum context length",
        "context_length_exceeded",
        "greater than the context length",
    ]
    .iter()
    .any(|words| refusal.contains(words))
}
/// One chat request: an empty reply and calls with unreadable arguments
/// (`arguments_error`) are returned for the agent loop to handle.
pub(super) async fn converse(
    name: &str,
    model: &Model,
    messages: &[Value],
    tools: &[Value],
    emit: &mut impl Sink,
) -> Result<Reply> {
    let route = match model.provider.as_str() {
        "openai_compatible" => "chat/completions",
        "openai_responses" => "responses",
        "anthropic" => "messages",
        _ => return Err(Fault::invalid("Choose a supported model provider.")),
    };
    super::accounting::check(name, model)?;
    super::managed::ensure(super::managed::CHAT, &model.base_url).await?;
    let mut body = body::build(model, messages, tools);
    let mut charge = super::accounting::Charge::begin(name, model).await?;
    let response = loop {
        let mut builder = request(
            model,
            reqwest::Method::POST,
            route,
            Duration::from_secs(1800),
        )?
        .header("accept", "text/event-stream");
        if model.provider == "anthropic"
            && body.get("thinking").is_some()
            && !model
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("anthropic-beta"))
        {
            builder = builder.header("anthropic-beta", "thinking-binding-controls-2026-08-01");
        }
        charge.dispatched();
        let res = match builder.json(&body).send().await {
            Ok(response) => response,
            Err(error) => {
                if error.is_connect() || error.is_builder() {
                    charge.rejected().await?;
                }
                return Err(network::unreachable(error));
            }
        };
        if res.status().is_success() {
            break res;
        }
        let code = res.status();
        if code.as_u16() == 400 && no_room(&refusal(res).await) {
            charge.rejected().await?;
            return Err(Fault::new(
                "provider",
                "The model has too little room for this chat. Raise the context length of the model server to 32k (in Ollama's app under Settings), or start a new chat.",
            ));
        }
        if code.as_u16() != 400 || !simplify(&mut body) {
            charge.rejected().await?;
            return Err(network::status(code));
        }
    };
    let mut reply = stream::consume(response, model, emit).await?;
    let cost = charge.finish(model, reply.usage).await;
    match cost {
        Ok(Some(cost)) => reply.cost = Some(cost),
        Ok(None) => {
            reply.warning = Some(if model.capped() {
                "The provider did not report full token usage. Cost is unknown. Further requests to this model are paused because its monthly limit cannot be checked."
            } else {
                "The provider did not report full token usage. Cost is unknown."
            });
        }
        Err(e) if model.priced() => return Err(e),
        Err(_) => reply.warning = Some("Could not save token usage."),
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_context_is_recognized() {
        for said in [
            "the prompt is longer than the context length currently available to the model",
            "the request exceeds the available context size, try increasing it",
            "this model's maximum context length is 8192 tokens",
        ] {
            assert!(no_room(said), "{said}");
        }
        assert!(!no_room("unknown field 'reasoning_effort'"));
    }
}
