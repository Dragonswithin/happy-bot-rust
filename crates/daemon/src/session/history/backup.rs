//! Happy Bot export version 1. Config serialization redacts credentials. The
//! conversations can contain private text, so the client creates the file 0600.
use super::{Chat, Fault, Result, Retention, Session, directory, path, store};
use happy_bot_core::schema::Config;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

const FORMAT: &str = "happy-bot-export";
fn invalid() -> Fault {
    Fault::invalid("Choose a valid Happy Bot version 1 export file.")
}
pub(in crate::session) fn export(s: &Session) -> Result {
    let index = s.archive.lock()?;
    let mut conversations = vec![];
    let snapshot = s.settings();
    let settings = json!(snapshot.value);
    let mut size = settings.to_string().len() + 4096;
    // The session view also contains temporary chats and unsaved revisions
    // after a disk failure. A full backup includes only persisted versions.
    let stored = if snapshot.value.history_days > 0 {
        index.stored_ids()?
    } else {
        BTreeSet::new()
    };
    for id in stored {
        let chat = Chat::from_disk(&id).map_err(|_| {
            Fault::failed("A conversation could not be read. The backup was not created.")
        })?;
        let value = json!(chat);
        size += value.to_string().len() + 1;
        if size > 128 * 1024 * 1024 {
            return Err(Fault::failed(
                "The backup exceeds the 128 MiB transfer limit. Export individual conversations as Markdown.",
            ));
        }
        conversations.push(value)
    }
    Ok(
        json!({"ok":true,"data":{"format":FORMAT,"version":1,"exported":chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%z").to_string(),"settings":settings,"conversations":conversations}}),
    )
}
pub(in crate::session) fn import(s: &Session, data: &Value) -> Result {
    if data["format"] != FORMAT || data["version"] != 1 || !data["settings"].is_object() {
        return Err(invalid());
    }
    let rows = data["conversations"].as_array().ok_or_else(invalid)?;
    // Apply the incoming policy before staging any private text. The
    // complete settings document is validated again at the commit below.
    let days = match data["settings"].get("history_days") {
        Some(value) => value.as_i64().ok_or_else(invalid)?,
        None => Config::default().history_days,
    };
    let retention = Retention::new(days);
    let index = s.archive.lock()?;
    if !index.active.is_empty() || s.jobs.busy(&["storage", "starter", "tune", "delete-model"]) {
        return Err(Fault::new(
            "busy",
            "Wait for chat and setup to finish before importing.",
        ));
    }
    let mut existing = index.ids()?;
    let mut incoming = vec![];
    for item in rows {
        let chat: Chat = serde_json::from_value(item.clone()).map_err(|_| invalid())?;
        chat.validate(&chat.id).map_err(|_| invalid())?;
        if !existing.insert(chat.id.clone()) || retention.expired(chat.updated, chat.pinned) {
            continue;
        }
        if path(&chat.id)?.is_symlink() {
            return Err(store::storage());
        }
        incoming.push((chat.id, item));
    }
    let mut moved = vec![];
    let result = (|| {
        if !incoming.is_empty() {
            let dir = directory()?;
            store::mkdir(&dir).map_err(|_| store::storage())?;
            let stage = tempfile::tempdir_in(&dir).map_err(|_| store::storage())?;
            for (id, item) in &incoming {
                store::save(&stage.path().join(id), item)?;
            }
            for (id, _) in &incoming {
                let file = path(id)?;
                fs::hard_link(stage.path().join(id), &file).map_err(|_| store::storage())?;
                moved.push(file);
            }
        }
        s.profile().change(|v| {
            *v = data["settings"].clone();
            Ok(())
        })
    })();
    let settings = match result {
        Ok(config) => config,
        Err(e) => {
            for file in moved {
                let _ = fs::remove_file(file);
            }
            return Err(e);
        }
    };
    // Nothing fallible after committing the profile. Existing chats are
    // pruned with other effects, where a failure produces a retryable warning.
    drop(index);
    let missing = settings
        .value
        .models
        .iter()
        .filter(|(_, m)| m.api_key.is_empty() && !happy_bot_core::loopback(&m.base_url))
        .map(|(name, _)| name)
        .collect::<Vec<_>>();
    Ok(json!({"ok":true,"conversations_added":moved.len(),"models_needing_keys":missing}))
}
