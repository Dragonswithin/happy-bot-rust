//! User-initiated connection checks and model setup. Discovery contacts only
//! configured loopback services and common local model endpoints.
mod catalog;
mod checks;
pub(super) mod installed;
#[cfg(target_os = "linux")]
mod starter;
#[cfg(windows)]
use super::absent::starter;
use super::{
    Session,
    api::{Fault, Input, Result},
    network, platform, provider,
};
use happy_bot_core::{
    Settings, loopback,
    schema::{Config, Model},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::LazyLock, time::Duration};
use url::Url;
/// Graphics memory available to one local model, for the picture generator.
pub(super) async fn graphics_budget() -> f64 {
    catalog::graphics_budget().await
}
static PRESETS: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("tools/presets.json")).unwrap());

fn allowed(c: &Config, m: &Model) -> Result<()> {
    network::endpoint(&m.base_url)?;
    if c.agent.local_only && !m.private() {
        return Err(Fault::new(
            "local_only",
            "Hosted models are turned off by Local Only.",
        ));
    }
    Ok(())
}
fn plain(url: &Url) -> bool {
    url.scheme() == "http"
        && !loopback(url.as_str())
        && !match url.host() {
            Some(url::Host::Ipv4(a)) => a.is_private() || a.is_link_local(),
            Some(url::Host::Ipv6(a)) => a.is_unique_local() || a.is_unicast_link_local(),
            _ => false,
        }
}
fn same_service(a: &str, b: &str) -> bool {
    network::endpoint(a)
        .ok()
        .zip(network::endpoint(b).ok())
        .is_some_and(|(a, b)| a.origin() == b.origin())
}
fn changed() -> Fault {
    Fault::new(
        "conflict",
        "The model changed during this check. Reload and try again.",
    )
}
fn model(c: &Config, name: &str) -> Result<Model> {
    let m = c
        .models
        .get(name)
        .ok_or_else(|| Fault::missing("Choose a configured model."))?;
    allowed(c, m)?;
    Ok(m.clone())
}
async fn extra(m: &Model, path: &str, body: Option<Value>) -> Option<Value> {
    if !m.private() {
        return None;
    }
    let mut url = network::endpoint(&m.base_url).ok()?;
    url.set_path(path);
    url.set_query(None);
    let client = network::client(&url, Duration::from_secs(3)).ok()?;
    let request = if let Some(body) = body {
        client.post(url).json(&body)
    } else {
        client.get(url)
    };
    let bytes = network::read(request.send().await.ok()?, 2 * 1024 * 1024)
        .await
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}
/// How many tokens Ollama gives a model that it has loaded. Others do not say.
async fn room(m: &Model) -> Option<u64> {
    let loaded = extra(m, "/api/ps", None).await?;
    loaded["models"]
        .as_array()?
        .iter()
        .find(|v| v["model"] == m.model || v["name"] == m.model)?["context_length"]
        .as_u64()
}
async fn info(m: &Model) -> Value {
    extra(m, "/api/show", Some(json!({"model":m.model})))
        .await
        .unwrap_or_default()
}
async fn thinking(m: &Model) -> Result {
    let data = info(m).await;
    let label = |v: &Value| {
        if v == false {
            "off".to_owned()
        } else {
            v.as_str().unwrap_or_default().to_owned()
        }
    };
    if let Some(values) = data["thinking"]["values"]
        .as_array()
        .filter(|v| !v.is_empty())
    {
        return Ok(
            json!({"ok":true,"known":true,"levels":values.iter().map(label).filter(|s|!s.is_empty()).collect::<Vec<_>>(),"default":label(&data["thinking"]["default"])}),
        );
    }
    Ok(json!({"ok":true,"known":false,"levels":["off","low","medium","high"],"default":""}))
}
async fn probe(c: &Config, r: &Input, own: bool) -> Result {
    let raw = r
        .arg(if own { "address" } else { "base_url" })
        .trim()
        .trim_end_matches('/');
    if raw.is_empty() || raw.chars().any(char::is_whitespace) {
        return Err(Fault::invalid("Enter the model service address."));
    }
    let mut candidates = vec![];
    let key = r.arg("api_key").trim();
    if own {
        let schemes: &[&str] = if raw.contains("://") {
            &[""]
        } else if key.is_empty() {
            &["https://", "http://"]
        } else {
            &["https://"]
        };
        for scheme in schemes {
            let base = format!("{scheme}{raw}");
            let url = network::endpoint(&base)?;
            if url.path() == "/" {
                candidates.push(format!("{base}/v1"));
            }
            candidates.push(base);
        }
    } else {
        candidates.push(raw.to_owned());
        if !raw.ends_with("/v1") {
            candidates.push(format!("{raw}/v1"));
        }
    }
    let mut failure = None;
    for base_url in candidates {
        let url = network::endpoint(&base_url)?;
        let existing = c
            .models
            .get(r.arg("name"))
            .filter(|e| same_service(&e.base_url, &base_url));
        let mut m = Model {
            provider: r.arg("provider").to_owned(),
            base_url: base_url.clone(),
            own_server: own || existing.is_some_and(|m| m.own_server),
            api_key: key.into(),
            ..Default::default()
        };
        if m.provider.is_empty()
            && let Some(p) = PRESETS
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["base_url"] == base_url)
        {
            m.provider = p["provider"].as_str().unwrap_or_default().into();
        }
        allowed(c, &m)?;
        if let Some(saved) = existing
            && r.body["api_key"].is_null()
        {
            m.api_key = saved.api_key.clone();
        }
        if let Some(headers) = r.body["headers"].as_object() {
            for (key, value) in headers {
                if let Some(v) = value
                    .as_str()
                    .or_else(|| existing?.headers.get(key).map(String::as_str))
                {
                    m.headers.insert(key.clone(), v.into());
                }
            }
        }
        if own && plain(&url) && !m.api_key.is_empty() && !r.flag("allow_unencrypted") {
            return Err(Fault::denied(
                "Use HTTPS before sending an API key to a public server.",
            ));
        }
        match provider::list(&m).await {
            Ok(data) if own => {
                let names: BTreeSet<_> = data["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v["id"].as_str())
                    .collect();
                if names.is_empty() {
                    return Err(Fault::failed("This server has no models yet."));
                }
                return Ok(
                    json!({"ok":true,"base_url":base_url,"models":names,"unencrypted":plain(&url)}),
                );
            }
            Ok(mut data) => {
                data["base_url"] = base_url.into();
                return Ok(data);
            }
            Err(e) => {
                failure.get_or_insert(e);
            }
        }
    }
    Err(failure.unwrap_or_else(|| Fault::failed("No model service answered.")))
}
pub(super) async fn discover(c: &Config) -> Result {
    let mut roots: BTreeSet<String> = [11434, 1234, 8080, 8000, 5001, 1337]
        .into_iter()
        .map(|p| format!("http://127.0.0.1:{p}"))
        .collect();
    for m in c.models.values().filter(|m| loopback(&m.base_url)) {
        roots.insert(m.base_url.trim_end_matches("/v1").into());
    }
    let mut checks = tokio::task::JoinSet::new();
    for root in roots.into_iter().take(48) {
        checks.spawn(async move{
            let port=network::endpoint(&root).ok()?.port_or_known_default()?;
            for suffix in ["/v1",""]{
                let base_url=format!("{root}{suffix}");
                let m=Model{base_url:base_url.clone(),..Default::default()};
                if let Ok(Ok(mut list))=tokio::time::timeout(Duration::from_secs(2),provider::list(&m)).await && let Some(items)=list["models"].as_array_mut().filter(|l|!l.is_empty()){
                    let status=extra(&m,"/api/ps",None).await;
                    let loaded=status.as_ref().and_then(|v|v["models"].as_array());
                    for item in &mut *items{
                        item["loaded"]=loaded.is_none_or(|list|list.iter().any(|v|v["name"]==item["id"]||v["model"]==item["id"])).into();
                    }
                    items.sort_by_key(|v|v["loaded"]!=true);
                    return Some(json!({"base_url":base_url,"port":port,"loaded_known":loaded.is_some(),"models":items}));
                }
            }
            None
        });
    }
    let mut services = vec![];
    while let Some(out) = checks.join_next().await {
        if let Ok(Some(mut service)) = out {
            let url = service["base_url"]
                .as_str()
                .unwrap_or_default()
                .trim_end_matches("/v1")
                .to_owned();
            for item in service["models"].as_array_mut().into_iter().flatten() {
                item["configured_as"] = json!(
                    c.models
                        .iter()
                        .find(|(_, m)| m.model == item["id"]
                            && m.base_url.trim_end_matches("/v1") == url)
                        .map(|(k, _)| k)
                );
            }
            services.push(service);
        }
    }
    services.sort_by_key(|v| v["port"].as_u64());
    Ok(json!({"ok":true,"services":services}))
}
fn name(c: &Config, preset: &str, id: &str, base: &str) -> String {
    if let Some((key, _)) = c
        .models
        .iter()
        .find(|(_, m)| m.base_url == base && m.model == id)
    {
        return key.clone();
    }
    let raw = if preset.is_empty() || id.to_ascii_lowercase().starts_with(preset) {
        id.into()
    } else {
        format!("{preset}-{id}")
    };
    let base = raw
        .split(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '.' | '-'))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base = base.trim_matches('-').chars().take(56).collect::<String>();
    let base = if base.is_empty() { "model" } else { &base };
    let mut candidate = base.to_string();
    let mut n = 2;
    while c.models.contains_key(&candidate) {
        candidate = format!("{base}-{n}");
        n += 1;
    }
    candidate
}
async fn add(s: &Session, r: &Input, runtime_window: Option<u64>) -> Result {
    let job = match r.arg("job") {
        "" => "main",
        v @ ("main" | "backup" | "none" | "router") => v,
        _ => return Err(Fault::invalid("Select a model role.")),
    };
    let c = &s.settings().value;
    let preset = r.arg("preset");
    let service = PRESETS
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == preset);
    if !preset.is_empty() && service.is_none() {
        return Err(Fault::invalid("Choose a supported preset."));
    }
    let base = service
        .and_then(|v| v["base_url"].as_str())
        .unwrap_or_else(|| r.arg("base_url"))
        .trim()
        .trim_end_matches('/');
    let url = network::endpoint(base)?;
    let own = r.flag("own_server") && service.is_none();
    if own && plain(&url) && !r.flag("allow_unencrypted") {
        return Ok(
            json!({"ok":false,"confirm":"unencrypted","error":"This public server uses plain HTTP. Use HTTPS or a VPN to keep your chats and key private."}),
        );
    }
    let id = r.arg("model").trim();
    if id.is_empty() {
        return Err(Fault::invalid("Choose a model first."));
    }
    let name = name(c, preset, id, base);
    let old = c.models.get(&name);
    let mut m = old.cloned().unwrap_or_default();
    m.model = id.into();
    m.base_url = base.into();
    m.own_server = own || m.own_server;
    if let Some(provider) = service
        .and_then(|s| s["provider"].as_str())
        .or_else(|| r.body["provider"].as_str())
    {
        m.provider = provider.into();
    } else if m.provider.is_empty() {
        m.provider = "openai_compatible".into();
    }
    if !r.arg("api_key").trim().is_empty() {
        m.api_key = r.arg("api_key").trim().into();
    }
    if service.is_some() && m.api_key.is_empty() {
        return Err(Fault::invalid("Enter your provider key."));
    }
    allowed(c, &m)?;
    if let Ok(found) = provider::list(&m).await
        && let Some(window) = found["models"]
            .as_array()
            .and_then(|rows| rows.iter().find(|v| v["id"] == id))
            .and_then(|v| v["context_window"].as_i64())
            .filter(|v| *v >= 1024)
    {
        m.context_window = window;
    }
    if m.private() {
        let data = info(&m).await;
        m.vision |= data["capabilities"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == "vision" || v == "multimodal"));
    }
    if let Some(preset) = service {
        if m.context_window == 0 {
            m.context_window = preset["context_window"].as_i64().unwrap_or_default();
        }
        if let Some(suggested) = preset["models"]
            .as_array()
            .and_then(|a| a.iter().find(|v| v["id"] == id))
        {
            for (key, field) in [
                ("input_price", &mut m.input_price),
                ("output_price", &mut m.output_price),
            ] {
                if let Value::Number(n) = &suggested[key] {
                    *field = n.clone();
                }
            }
            if let Value::Number(n) = &suggested["cache_read_price"] {
                m.cache_read_price = Some(n.clone());
            }
            if let Value::Number(n) = &suggested["cache_write_price"] {
                m.cache_write_price = Some(n.clone());
            }
        }
    }
    if let Some(window) = runtime_window {
        m.context_window = window as i64;
    }
    let mut doc = json!(m);
    doc["api_key"] = json!(m.api_key);
    doc["headers"] = json!(m.headers);
    let checked = Settings::parse(
        json!({"models":{(&name):doc}}).to_string().as_bytes(),
        &platform::home(),
    )
    .map_err(Fault::invalid)?;
    let (mut output, profile) = checks::run(&name, &checked.value.models[&name]).await;
    if profile["answer_failed"] == true {
        return Err(Fault::failed(format!(
            "No model was added. {}",
            output["results"][0]["detail"].as_str().unwrap_or_default()
        )));
    }
    if job == "router" && profile["tools"] != "verified" {
        return Err(Fault::invalid(
            "Choose a router that can call tools and use their results.",
        ));
    }
    if let Some(room) = room(&m).await {
        checks::judge_room(&mut output, room);
        if m.context_window == 0 && room >= checks::ROOM {
            doc["context_window"] = room.into();
        }
    }
    doc["routing_profile"] = profile;
    let before = json!(old);
    let updated = s.profile().change(|v| {
        if v["models"][&name] != before {
            return Err(changed());
        }
        if job == "router" {
            for item in v["models"].as_object_mut().unwrap().values_mut() {
                item["chat_router"] = false.into();
            }
            doc["chat_router"] = true.into();
            v["auto_rank_models"] = true.into();
        }
        v["models"][&name] = doc;
        let mut order = v["model_order"].as_array().cloned().unwrap_or_default();
        if matches!(job, "main" | "backup") {
            order.retain(|n| n != &name);
            order.insert(
                usize::from(job == "backup" && !order.is_empty()),
                json!(name),
            );
        } else if !order.contains(&json!(name)) {
            order.push(json!(name));
        }
        v["active_model"] = order[0].clone();
        v["model_order"] = order.into();
        Ok(())
    })?;
    output["settings"] = json!(updated.value);
    Ok(output)
}
pub(super) async fn route(s: &std::sync::Arc<Session>, r: &Input) -> Result {
    let c = &s.settings().value;
    match r.path.as_str() {
        "/setup/options" | "/setup/options/refresh" => {
            catalog::options(s, r.method == "POST", r.flag("force")).await
        }
        "/models/installed" | "/models/installed/delete" => installed::route(s, r).await,
        "/models/starter" | "/models/starter/stop" => starter::route(s.clone(), r).await,
        "/models/presets" => Ok(json!({"ok":true,"presets":*PRESETS})),
        "/models/probe" => probe(c, r, false).await,
        "/models/discover" => discover(c).await,
        "/models/own-server" => probe(c, r, true).await,
        "/models/use" => add(s, r, None).await,
        // The reference names no default model here: 404 without a known name.
        "/models/thinking" if !c.models.contains_key(r.arg("name")) => {
            Err(Fault::missing("There is no such model."))
        }
        _ => {
            let name = if r.arg("name").is_empty() {
                c.ranked().first().copied().unwrap_or_default()
            } else {
                r.arg("name")
            };
            let m = model(c, name)?;
            if r.path == "/models/thinking" {
                return thinking(&m).await;
            }
            if r.path == "/models/test" {
                return checks::ready(name, &m).await;
            }
            let (mut result, profile) = checks::run(name, &m).await;
            let room = room(&m).await;
            if let Some(room) = room {
                checks::judge_room(&mut result, room);
            }
            s.profile().change(|v| {
                if v["models"][name] != json!(m) {
                    return Err(changed());
                }
                v["models"][name]["routing_profile"] = profile;
                if let Some(room) = room.filter(|v| m.context_window == 0 && *v >= checks::ROOM) {
                    v["models"][name]["context_window"] = room.into();
                }
                Ok(())
            })?;
            Ok(result)
        }
    }
}
