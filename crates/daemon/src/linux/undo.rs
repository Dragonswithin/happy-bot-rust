//! Private, bounded journal shared by direct and assistant changes.
use super::{
    api::{Fault, Result},
    platform, store,
};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Mutex};

static LOCK: Mutex<()> = Mutex::new(());
fn path() -> PathBuf {
    platform::runtime_root().join("undo.jsonl")
}
fn read() -> Result<Vec<Value>> {
    let data = store::bytes(&path(), 8 * 1024 * 1024)
        .map_err(|_| store::storage())?
        .unwrap_or_default();
    data.split(|b| *b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|line| serde_json::from_slice(line).map_err(|_| store::storage()))
        .collect()
}
fn write(entries: &[Value]) -> Result<()> {
    let mut bytes = Vec::new();
    for item in entries.iter().skip(entries.len().saturating_sub(200)) {
        serde_json::to_writer(&mut bytes, item).map_err(|_| store::storage())?;
        bytes.push(b'\n');
    }
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(store::storage());
    }
    store::replace(&path(), &bytes)
}
pub(super) fn record(kind: &str, summary: &str, data: Value) -> Result<()> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    let mut entries = read()?;
    entries.push(json!({"id":&store::random_id()?[..12],"time":chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%z").to_string(),"kind":kind,"summary":summary,"data":data,"undone":false}));
    write(&entries)
}
pub(super) fn clear() -> Result<()> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    super::documents::clear_backups()?;
    if path().exists() {
        std::fs::remove_file(path()).map_err(|_| store::storage())?
    }
    Ok(())
}
pub(super) fn recent(limit: usize) -> Result<Vec<Value>> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    Ok(read()?
        .into_iter()
        .rev()
        .filter(|e| e["undone"] == false)
        .take(limit)
        .map(|mut e| {
            e.as_object_mut().unwrap().remove("data");
            e
        })
        .collect())
}
pub(super) fn target(id: &str) -> Result {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    read()?
        .into_iter()
        .rev()
        .find(|e| e["undone"] == false && (id.is_empty() || e["id"] == id))
        .ok_or_else(|| Fault::invalid("No matching change is available to undo."))
}
pub(super) fn mark(id: &Value) -> Result<()> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    let mut entries = read()?;
    if let Some(entry) = entries.iter_mut().find(|v| v["id"] == *id) {
        entry["undone"] = true.into();
        write(&entries)?
    }
    Ok(())
}
