//! Private, bounded journal shared by direct and assistant changes.
use super::{
    api::{Fault, Result},
    documents, platform, store,
};
use serde_json::{Value, json};
use std::{collections::HashSet, path::PathBuf, sync::Mutex};

static LOCK: Mutex<()> = Mutex::new(());
const MAX_ENTRIES: usize = 200;
const MAX_SNAPSHOTS: u64 = 64 * 1024 * 1024;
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
fn backup(entry: &Value) -> Option<&str> {
    entry["data"]["backup"].as_str()
}

fn retained(entries: &[Value]) -> usize {
    let mut available = MAX_SNAPSHOTS;
    for (index, entry) in entries.iter().enumerate().rev().take(MAX_ENTRIES) {
        if entry["undone"] == true || backup(entry).is_none() {
            continue;
        }
        // Journals from previous releases did not store the size.
        let size = entry["data"]["backup_bytes"]
            .as_u64()
            .unwrap_or(documents::BACKUP_LIMIT);
        let Some(rest) = available.checked_sub(size) else {
            return index + 1;
        };
        available = rest;
    }
    entries.len().saturating_sub(MAX_ENTRIES)
}
fn write(entries: &[Value]) -> Result<()> {
    let (expired, keep) = entries.split_at(retained(entries));
    let mut bytes = Vec::new();
    for item in keep {
        serde_json::to_writer(&mut bytes, item).map_err(|_| store::storage())?;
        bytes.push(b'\n');
    }
    if bytes.len() > 8 * 1024 * 1024 {
        return Err(store::storage());
    }
    store::replace(&path(), &bytes)?;
    if !expired.is_empty() {
        let live: HashSet<_> = keep.iter().filter_map(backup).collect();
        for token in expired.iter().filter_map(backup) {
            if !live.contains(token) {
                documents::discard_backup(token);
            }
        }
    }
    Ok(())
}
pub(super) fn record(kind: &str, summary: &str, data: Value) -> Result<()> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    let mut entries = read()?;
    entries.push(json!({
        "id": &store::random_id()?[..12],
        "time": chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%z").to_string(),
        "kind":kind, "summary":summary, "data":data, "undone":false
    }));
    write(&entries)
}
/// Run once with the session lock held, before accepting edits. This also
/// reclaims snapshots left by older releases and interrupted commits.
pub(super) fn recover() -> Result<()> {
    let entries = read()?;
    if retained(&entries) > 0 {
        write(&entries)?;
    }
    let live = entries[retained(&entries)..]
        .iter()
        .filter(|e| e["undone"] != true)
        .filter_map(backup)
        .collect();
    documents::prune_backups(&live)
}
pub(super) fn clear() -> Result<()> {
    let _edit = documents::EDIT.lock().map_err(|_| store::storage())?;
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    if path().exists() {
        std::fs::remove_file(path()).map_err(|_| store::storage())?
    }
    documents::prune_backups(&HashSet::new())
}
pub(super) fn recent(limit: usize) -> Result<Vec<Value>> {
    let _guard = LOCK.lock().map_err(|_| store::storage())?;
    Ok(read()?
        .into_iter()
        .rev()
        .filter(|e| e["undone"] == false)
        .take(limit)
        .map(|mut e| {
            if let Some(object) = e.as_object_mut() {
                object.remove("data");
            }
            e
        })
        .collect())
}
/// Whether undoing a change takes something away that was made or written.
pub(super) fn removes(entry: &Value) -> bool {
    matches!(
        entry["kind"].as_str(),
        Some(
            "file_created"
                | "file_replaced"
                | "copied"
                | "file_appended"
                | "widget_added"
                | "output_created"
        )
    )
}
/// The id of the newest change, or nothing before the first.
pub(super) fn newest() -> String {
    let Ok(_guard) = LOCK.lock() else {
        return String::new();
    };
    read()
        .ok()
        .and_then(|entries| entries.last()?["id"].as_str().map(str::to_owned))
        .unwrap_or_default()
}
/// The files that `tool` made or rewrote after the change with the id `mark`.
pub(super) fn made_since(mark: &str, tool: &str) -> Vec<String> {
    let Ok(_guard) = LOCK.lock() else {
        return vec![];
    };
    read()
        .unwrap_or_default()
        .iter()
        .rev()
        .take_while(|e| e["id"] != mark)
        .filter(|e| e["data"]["tool"] == tool)
        .filter_map(|e| match e["kind"].as_str()? {
            "file_created" | "file_replaced" => e["data"]["path"].as_str(),
            "output_created" | "copied" => e["data"]["copy"].as_str(),
            _ => None,
        })
        .map(str::to_owned)
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn byte_limit_can_evict_earlier_than_entry_limit() {
        let mut records = vec![json!({"data":{"backup":"legacy"}}); 14];
        assert_eq!(retained(&records), 1);
        records[1]["undone"] = true.into();
        assert_eq!(retained(&records), 0);
        records[1]["undone"] = false.into();
        records[1]["data"]["backup_bytes"] = json!(1024);
        assert_eq!(retained(&records), 0);
    }
}
