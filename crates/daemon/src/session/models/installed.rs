//! Model files are owned by Ollama. Only its API removes blobs, since a blob
//! may be referenced by several models. Confirm both the local and API revision.
use super::super::{api, engine, managed, store};
use super::{Config, Fault, Input, Result, Session, discover, loopback, network, platform};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub(in crate::session) fn root(c: &Config) -> PathBuf {
    let choice = c
        .storage
        .models
        .as_ref()
        .unwrap_or(&c.storage.large_downloads);
    let base = if choice.is_empty() {
        platform::data_root().join("features")
    } else {
        PathBuf::from(choice)
    };
    base.join("local-chat")
}

fn digest(s: &str) -> Option<&str> {
    let key = s.strip_prefix("sha256:").unwrap_or(s);
    (key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())).then_some(key)
}

fn manifest(path: &Path, root: &Path, complete: bool) -> Option<(u64, String, String)> {
    let bytes = store::bytes(path, 1024 * 1024).ok()??;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let layers = value["layers"].as_array().filter(|l| !l.is_empty())?;
    let mut size = 0u64;
    let mut original = String::new();
    for layer in layers.iter().chain([&value["config"]]) {
        let n = layer["size"].as_u64()?;
        size = size.checked_add(n)?;
        let key = layer["digest"].as_str().and_then(digest);
        if complete {
            let blob = root.join("blobs").join(format!("sha256-{}", key?));
            let meta = fs::symlink_metadata(blob).ok()?;
            if !meta.is_file() || meta.len() != n {
                return None;
            }
        }
        if layer["mediaType"] == "application/vnd.docker.distribution.manifest.v2+json" {
            original = key.unwrap_or_default().into()
        }
    }
    Some((size, store::hash(&bytes), original))
}
pub(super) fn downloaded(location: &Path, model: &str) -> bool {
    let Some((family, tag)) = model.split_once(':') else {
        return false;
    };
    let root = location.join("models");
    let path = root
        .join("manifests/registry.ollama.ai/library")
        .join(family)
        .join(tag);
    manifest(&path, &root, true).is_some()
}
fn entries(path: &Path, dirs: bool) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter(move |item| {
            item.file_type()
                .is_ok_and(|ty| if dirs { ty.is_dir() } else { ty.is_file() })
        })
        .map(|item| item.path())
}
fn name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or_default()
}
fn local(location: &Path) -> Vec<Value> {
    let root = location.join("models");
    let mut rows = vec![];
    for reg in entries(&root.join("manifests"), true) {
        for ns in entries(&reg, true) {
            for family in entries(&ns, true) {
                for tag in entries(&family, false) {
                    let Some((size, hash, original)) = manifest(&tag, &root, false) else {
                        continue;
                    };
                    let mut id = format!("{}:{}", name(&family), name(&tag));
                    if name(&reg) != "registry.ollama.ai" || name(&ns) != "library" {
                        id = format!("{}/{id}", name(&ns))
                    }
                    if name(&reg) != "registry.ollama.ai" {
                        id = format!("{}/{id}", name(&reg))
                    }
                    rows.push(json!({"model":id,"source":"managed","size":size,"digest":hash,"original_digest":original,"deletable":true}));
                    if rows.len() >= 4096 {
                        return rows;
                    }
                }
            }
        }
    }
    rows.sort_by(|a, b| a["model"].as_str().cmp(&b["model"].as_str()));
    rows
}
fn endpoint(raw: &str) -> Option<String> {
    let mut url = network::endpoint(raw).ok()?;
    if !loopback(raw) || url.port()? < 1024 || url.scheme() != "http" {
        return None;
    }
    if url.host_str() == Some("localhost") {
        url.set_host(Some("127.0.0.1")).ok()?;
    }
    matches!(url.host_str()?, "127.0.0.1" | "[::1]").then(|| url.origin().ascii_serialization())
}
fn same(base: &str, id: &str, addr: &str, model: &str) -> bool {
    endpoint(base).as_deref() == Some(addr)
        && (id == model || model.strip_suffix(":latest") == Some(id))
}
async fn at(addr: &str) -> Result<Vec<Value>> {
    let tags = tokio::time::timeout(
        Duration::from_secs(3),
        engine::query(addr, "/api/tags", None),
    )
    .await
    .map_err(|_| Fault::failed("The model service took too long."))??;
    let items = tags["models"]
        .as_array()
        .ok_or_else(|| Fault::failed("The model inventory is unavailable."))?;
    Ok(items.iter().take(4096).filter_map(|v|{
   let key=digest(v["digest"].as_str()?)?;
   let id=v["name"].as_str()?;
   Some(json!({"model":id,"source":addr,"size":v["size"].as_u64().unwrap_or(0),"digest":key,"deletable":true}))
 }).collect())
}
async fn inventory(c: &Config) -> Result<Vec<Value>> {
    let location = root(c);
    let mut rows = api::blocking(move || Ok(local(&location))).await?;
    let own = managed::chat().map(|v| v.0).unwrap_or_default();
    let services = discover(c).await?;
    let mut requests = tokio::task::JoinSet::new();
    for service in services["services"].as_array().into_iter().flatten() {
        let Some(addr) = service["base_url"]
            .as_str()
            .and_then(endpoint)
            .filter(|v| v != &own)
        else {
            continue;
        };
        let src = service.clone();
        requests.spawn(async move {
            match at(&addr).await {
                Ok(v) => v,
                Err(_) if src["loaded_known"] == true => src["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|v| v["loaded"] == true)
                    .map(|v| json!({"model":v["id"],"source":addr,"deletable":false,"size":0}))
                    .collect(),
                Err(_) => vec![],
            }
        });
    }
    while let Some(v) = requests.join_next().await {
        if let Ok(v) = v {
            rows.extend(v)
        }
    }
    for row in &mut rows {
        let source = row["source"].as_str().unwrap_or_default();
        let addr = if source == "managed" { &own } else { source };
        let model = row["model"].as_str().unwrap_or_default();
        let mut matching = c
            .models
            .values()
            .filter(|m| same(&m.base_url, &m.model, addr, model));
        let configured = matching.clone().next().is_some();
        let router = matching.any(|m| m.chat_router);
        row["configured"] = configured.into();
        row["router"] = router.into();
    }
    Ok(rows)
}
fn stale() -> Fault {
    Fault::new(
        "conflict",
        "This download has changed or is no longer available. Refresh the list.",
    )
}
async fn delete(s: &Session, r: &Input) -> Result {
    let model = r.arg("model");
    let source = r.arg("source");
    let key = digest(r.arg("digest")).ok_or_else(stale)?;
    let managed = source == "managed";
    let job = s.jobs.start(
        "delete-model",
        &["starter", "tune", "storage", "engine"],
        json!({}),
    )?;
    if s.archive.busy() {
        return Err(Fault::new(
            "busy",
            "Wait for chat to finish before removing a model.",
        ));
    }
    let c = &s.settings().value;
    let row = inventory(c)
        .await?
        .into_iter()
        .find(|v| {
            v["source"] == source
                && v["model"] == model
                && v["digest"] == key
                && v["deletable"] == true
        })
        .ok_or_else(stale)?;
    let addr = if managed {
        if managed::chat().is_none() {
            super::starter::configure(&root(c), false).await?;
        }
        managed::chat().ok_or_else(stale)?.0
    } else {
        endpoint(source).filter(|u| u == source).ok_or_else(stale)?
    };
    let _lock = managed::CHAT_LOCK.lock().await;
    let started = managed && engine::query(&addr, "/api/version", None).await.is_err();
    if started {
        managed::control("start", managed::CHAT).await?;
    }
    let result = async {
        if started {
            managed::wait(&addr, "/api/version").await?;
        }
        if !at(&addr).await?.iter().any(|v| {
            v["model"] == model
                && (v["digest"] == key || managed && v["digest"] == row["original_digest"])
        }) || s.archive.busy()
        {
            return Err(stale());
        }
        let url = network::endpoint(&format!("{addr}/api/delete"))?;
        let reply = network::client(&url, Duration::from_secs(30))?
            .delete(url)
            .json(&json!({"model":model}))
            .send()
            .await
            .map_err(network::unreachable)?;
        network::read(reply, 65536).await?;
        let updated = s.profile().change(|v| {
            let models = v["models"].as_object_mut().ok_or_else(store::storage)?;
            models.retain(|_, m| {
                !same(
                    m["base_url"].as_str().unwrap_or_default(),
                    m["model"].as_str().unwrap_or_default(),
                    &addr,
                    model,
                )
            });
            let names = models
                .keys()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>();
            let order = v["model_order"].as_array_mut().ok_or_else(store::storage)?;
            order.retain(|name| name.as_str().is_some_and(|n| names.contains(n)));
            v["active_model"] = order.first().cloned().unwrap_or_else(|| json!(""));
            Ok(())
        })?;
        Ok(json!({"ok":true,"chat_ready":!updated.value.models.is_empty()}))
    }
    .await;
    if started {
        let _ = managed::control("stop", managed::CHAT).await;
    }
    job.finish(result.clone());
    result
}
pub(super) async fn route(s: &Session, r: &Input) -> Result {
    if r.method == "POST" {
        delete(s, r).await
    } else {
        Ok(json!({"ok":true,"models":inventory(&s.settings().value).await?}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn downloaded_requires_every_blob_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let hash = "1".repeat(64);
        let layer = json!({"digest":format!("sha256:{hash}"),"size":9,"mediaType":"application/vnd.docker.distribution.manifest.v2+json"});
        let manifest = root.join("models/manifests/registry.ollama.ai/library/fake/latest");
        store::save(&manifest, &json!({"layers":[layer],"config":layer})).unwrap();
        let blob = root.join(format!("models/blobs/sha256-{hash}"));
        assert_eq!(local(root)[0]["size"], 18);
        assert_eq!(local(root)[0]["original_digest"], hash);
        for len in [0, 3, 9, 11] {
            store::replace(&blob, &vec![0u8; len]).unwrap();
            assert_eq!(downloaded(root, "fake:latest"), len == 9);
        }
    }
    #[test]
    fn aliases_require_the_same_local_service() {
        assert!(same(
            "http://localhost:11434/v1",
            "m",
            "http://127.0.0.1:11434",
            "m:latest"
        ));
        assert!(!same(
            "http://localhost:11435/v1",
            "m",
            "http://127.0.0.1:11434",
            "m:latest"
        ));
        assert!(endpoint("http://example.org:11434").is_none());
    }
}
