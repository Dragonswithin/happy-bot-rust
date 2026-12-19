//! Local chat engine inventory and memory estimates. Management is limited to
//! Happy Bot's marked user unit. Inventory reads only configured loopback services.
pub(super) mod tuning;
use super::{
    Session,
    api::{self, Fault, Input, Result},
    managed::{self, CHAT, variable},
    network, process, store,
};
use happy_bot_core::{loopback, schema::Config};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::PathBuf, time::Duration};

const GIB: f64 = 1073741824.;
const SIZES: [u64; 10] = [
    8192, 16384, 24576, 32768, 49152, 65536, 98304, 131072, 196608, 262144,
];
const HEADER: &str = "# Managed by Happy Bot Rust\n[Service]\n";
fn settings_path() -> PathBuf {
    managed::dir().join(format!("{CHAT}.d/90-happy-bot-rust.conf"))
}
fn owned() -> Result<(String, String)> {
    // The reference answers every engine error with 400 `invalid`.
    managed::chat().ok_or_else(|| {
        Fault::invalid("Only Happy Bot’s own local chat engine has engine settings.")
    })
}
fn overrides() -> Result<String> {
    let bytes = store::bytes(&settings_path(), 8192)
        .map_err(|_| store::storage())?
        .unwrap_or_default();
    let text = String::from_utf8(bytes).map_err(|_| store::storage())?;
    if !text.is_empty() && !text.starts_with(HEADER) {
        return Err(Fault::new(
            "conflict",
            "Another file occupies the engine settings path.",
        ));
    }
    Ok(text)
}
fn options(text: &str) -> Value {
    json!({"current":variable(text,"OLLAMA_CONTEXT_LENGTH").and_then(|v|v.parse::<u64>().ok()).unwrap_or(24576),
        "keep_alive":variable(text,"OLLAMA_KEEP_ALIVE").unwrap_or("5m"),
        "memory_saver":variable(text,"OLLAMA_KV_CACHE_TYPE")==Some("q8_0"),
        "threads":variable(text,"LLAMA_ARG_THREADS").and_then(|v|v.parse::<usize>().ok()).unwrap_or_default(),
        "backend":variable(text,"OLLAMA_LLM_LIBRARY").filter(|v|*v=="vulkan").unwrap_or("")})
}
pub(super) async fn query(addr: &str, path: &str, data: Option<Value>) -> Result {
    if !loopback(addr) {
        return Err(Fault::denied("Choose a service on this computer."));
    }
    let url = network::endpoint(&format!("{addr}{path}"))?;
    let http = network::client(&url, Duration::from_secs(8))?;
    let reply = match data {
        Some(body) => http.post(url).json(&body),
        None => http.get(url),
    }
    .send()
    .await
    .map_err(network::unreachable)?;
    serde_json::from_slice(&network::read(reply, 8 * 1024 * 1024).await?)
        .map_err(|_| Fault::failed("The local chat engine sent an invalid response."))
}
fn origin(url: &str) -> Option<String> {
    network::endpoint(url)
        .ok()
        .map(|u| u.origin().ascii_serialization())
}
fn detail(info: &Value, key: &str) -> Option<u64> {
    let arch = info["general.architecture"].as_str()?;
    let value = &info[format!("{arch}.{key}")];
    value
        .as_u64()
        .or_else(|| value.as_array()?.iter().filter_map(Value::as_u64).max())
        .filter(|n| *n > 0)
}
fn cache(info: &Value) -> Option<f64> {
    let n = |key| detail(info, key);
    let layers = n("block_count")?.div_ceil(n("full_attention_interval").unwrap_or(1));
    let heads = n("attention.head_count");
    let kv = n("attention.head_count_kv").or(heads)?;
    let key = n("attention.key_length").or_else(|| Some(n("embedding_length")? / heads?))?;
    let value = n("attention.value_length").unwrap_or(key);
    Some(layers as f64 * kv as f64 * (key as f64 + value as f64) * 2.)
}
fn gib(bytes: f64) -> f64 {
    (bytes / GIB * 10.).round() / 10.
}
pub(super) fn available() -> f64 {
    std::fs::read_to_string("/proc/meminfo")
        .unwrap_or_default()
        .lines()
        .find_map(|line| {
            line.strip_prefix("MemAvailable:")?
                .split_whitespace()
                .next()?
                .parse::<f64>()
                .ok()
        })
        .unwrap_or(0.)
        * 1024.
}
fn plan(mut result: Value, info: &Value, weights: f64, memory: f64) -> Value {
    let current = result["current"].as_u64().unwrap_or(24576);
    let limit = detail(info, "context_length").unwrap_or(262144);
    let per = cache(info).unwrap_or_default()
        * if result["memory_saver"] == true {
            34. / 64.
        } else {
            1.
        };
    let mut choices = Vec::new();
    let mut suggested = None;
    for size in SIZES
        .into_iter()
        .filter(|v| *v <= limit)
        .chain([current])
        .collect::<BTreeSet<_>>()
    {
        let known = weights > 0. && per > 0.;
        let needed = weights + 1.5 * GIB + per * size as f64;
        let fits = !known || needed + 2. * GIB <= memory;
        if fits && known && (size <= 65536 || suggested.is_none()) {
            suggested = Some((size, needed))
        }
        choices.push(json!({"tokens":size,"memory_gib":known.then(||gib(needed)),"fits":fits}));
    }
    result["choices"] = choices.into();
    result["recommended"] = suggested.map(|v| v.0).unwrap_or(current).into();
    result["suggested_keep_alive"] = if suggested.is_some_and(|v| v.1 <= memory * 0.5) {
        "1h"
    } else {
        "5m"
    }
    .into();
    result["weights_gib"] = gib(weights).into();
    result["memory_gib"] = gib(memory).into();
    result["max"] = limit.into();
    result
}
async fn details(c: &Config, name: &str) -> Result {
    let (addr, _) = owned()?;
    let model = c
        .models
        .get(name)
        .filter(|m| origin(&m.base_url).as_ref() == Some(&addr))
        .ok_or_else(|| Fault::invalid("Choose a model on Happy Bot’s local engine."))?;
    estimate(&addr, &model.model).await
}
pub(super) async fn estimate(addr: &str, model: &str) -> Result {
    let (expected, unit) = owned()?;
    if expected != addr {
        return Err(Fault::invalid("The local chat service has changed."));
    }
    let (info, tags, loaded) = tokio::join!(
        query(addr, "/api/show", Some(json!({"model":model}))),
        query(addr, "/api/tags", None),
        query(addr, "/api/ps", None)
    );
    let info = info.unwrap_or_default();
    let tags = tags.unwrap_or_default();
    let loaded = loaded.unwrap_or_default();
    let has = |item: &&Value| item["name"] == model || item["model"] == model;
    let size = tags["models"]
        .as_array()
        .and_then(|a| a.iter().find(has))
        .and_then(|m| m["size"].as_f64())
        .unwrap_or_default();
    let mut value = plan(
        options(&format!("{unit}\n{}", overrides()?)),
        &info["model_info"],
        size,
        available(),
    );
    value["ok"] = true.into();
    value["loaded"] = loaded["models"]
        .as_array()
        .and_then(|a| a.iter().find(has))
        .is_some()
        .into();
    value["cpu_threads"] = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .into();

    Ok(value)
}

fn drop_in(mut old: Value, patch: &Value) -> Result<String> {
    if let Some(ctx) = patch.get("context") {
        if !ctx
            .as_u64()
            .is_some_and(|n| (4096..=1048576).contains(&n) && n % 1024 == 0)
        {
            return Err(Fault::invalid("Choose a context size from the list."));
        }
        old["current"] = ctx.clone();
    }
    if let Some(v) = patch.get("keep_alive") {
        old["keep_alive"] = v.clone()
    }
    if let Some(v) = patch.get("memory_saver") {
        old["memory_saver"] = v.clone()
    }
    let keep = old["keep_alive"]
        .as_str()
        .filter(|v| matches!(*v, "0" | "5m" | "1h" | "-1"))
        .ok_or_else(|| Fault::invalid("Choose a time to keep the model loaded."))?;
    let save = old["memory_saver"]
        .as_bool()
        .ok_or_else(|| Fault::invalid("The memory saver is on or off."))?;
    if ["context", "keep_alive", "memory_saver"]
        .iter()
        .all(|k| patch.get(k).is_none())
    {
        return Err(Fault::invalid("Nothing to change."));
    }
    let mode = if save { "q8_0" } else { "f16" };
    let threads = old["threads"].as_u64().unwrap_or(0);
    let overrides = tuning::environment(threads, old["backend"] == "vulkan");
    Ok(format!(
        "{HEADER}{overrides}Environment=OLLAMA_CONTEXT_LENGTH={}\nEnvironment=OLLAMA_KEEP_ALIVE={keep}\nEnvironment=OLLAMA_FLASH_ATTENTION={save}\nEnvironment=OLLAMA_KV_CACHE_TYPE={mode}\n",
        old["current"]
    ))
}
async fn reload(addr: &str, running: bool) -> Result<()> {
    process::text("systemctl", &["--user", "daemon-reload"]).await?;
    if running {
        managed::control("restart", CHAT).await?;
        managed::wait(addr, "/api/version").await?;
    }
    Ok(())
}
pub(super) async fn apply(s: &Session, changes: &Value) -> Result {
    let _guard = managed::CHAT_LOCK.lock().await;
    let (addr, unit) = owned()?;
    let old = overrides()?;
    let changed = drop_in(options(&format!("{unit}\n{old}")), changes)?;
    if s.archive.busy() {
        return Err(Fault::new(
            "busy",
            "Wait for chat to finish before changing engine settings.",
        ));
    }
    let running = process::text(
        "systemctl",
        &["--user", "show", "--value", "-p", "ActiveState", CHAT],
    )
    .await?
        == "active";
    let path = settings_path();
    store::replace(&path, changed.as_bytes())?;
    let result=async {
        reload(&addr,running).await?;
        if let Some(ctx)=changes.get("context"){
            s.profile().change(|v|{
                for model in v["models"].as_object_mut().ok_or_else(store::storage)?.values_mut(){
                    if model["base_url"].as_str().and_then(origin).as_ref()==Some(&addr){model["context_window"]=ctx.clone()}
                }
                Ok(())
            })?;
        }
        Ok(json!({"ok":true,"restarted":running,"message":if running{"Engine settings saved. The engine restarted."}else{"Engine settings saved."}}))
    }.await;
    if result.is_err() {
        if old.is_empty() {
            std::fs::remove_file(&path).map_err(|_| store::storage())?
        } else {
            store::replace(&path, old.as_bytes())?
        }
        reload(&addr, running).await.map_err(|_| {
            Fault::failed("The settings were restored but the engine could not be restarted.")
        })?;
    }
    result
}

pub(super) async fn route(s: &Session, r: &Input) -> Result {
    let _change = if r.method == "POST" {
        Some(s.jobs.start(
            "engine",
            &["starter", "storage", "tune", "delete-model"],
            json!({}),
        )?)
    } else {
        None
    };
    if r.method == "POST" && (s.archive.busy() || s.jobs.busy(&["tune"])) {
        return Err(Fault::new(
            "busy",
            "Wait for the current operation to finish.",
        ));
    }
    match (r.method.as_str(), r.path.as_str()) {
        ("GET", "/models/local-engine") => {
            let mut value = details(&s.settings().value, r.arg("name")).await?;
            value["tune"] = s.jobs.status("tune");
            value["tuning"] = tuning::record(s);
            value["tuning_summary"] = tuning::summary(s).into();
            Ok(value)
        }
        ("POST", "/models/local-engine") => apply(s, &r.body).await,
        ("POST", "/models/local-engine/restart") => {
            let _guard = managed::CHAT_LOCK.lock().await;
            let (addr, _) = owned()?;
            managed::control("restart", CHAT).await?;
            managed::wait(&addr, "/api/version").await?;
            Ok(api::ok())
        }
        _ => Err(Fault::missing("Unknown engine request.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_and_limits_follow_the_actual_model() {
        let info = json!({"general.architecture":"x","x.block_count":32,"x.full_attention_interval":4,"x.attention.head_count":32,"x.attention.head_count_kv":[0,8],"x.embedding_length":4096,"x.context_length":32768});
        assert_eq!(cache(&info), Some(32768.));
        let view = plan(options(""), &info, 4. * GIB, 16. * GIB);
        assert_eq!(view["recommended"], 32768);
        assert_eq!(view["choices"].as_array().unwrap().len(), 4);
        assert_eq!(
            plan(options(""), &Value::Null, 0., 0.)["recommended"],
            24576
        );
    }
    #[test]
    fn only_typed_drop_in_settings() {
        for patch in [
            json!({"context":12345}),
            json!({"keep_alive":"5m\nExecStart=/bin/false"}),
            json!({"memory_saver":1}),
            json!({}),
        ] {
            assert!(drop_in(options(""), &patch).is_err())
        }
        let next = drop_in(options(""), &json!({"context":8192,"memory_saver":true})).unwrap();
        assert_eq!(options(&next)["current"], 8192);
        assert_eq!(options(&next)["memory_saver"], true)
    }
}
