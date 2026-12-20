//! Happy Bot export version 1. Config serialization redacts credentials. The
//! conversations can contain private text, so the client creates the file 0600.
use super::{Chat, Fault, Input, Result, Session, directory, path, store};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs};

const FORMAT: &str = "happy-bot-export";
fn invalid() -> Fault {
    Fault::invalid("Choose a valid Happy Bot version 1 export file.")
}
fn export(s: &Session) -> Result {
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
fn import(s: &Session, data: &Value) -> Result {
    if data["format"] != FORMAT || data["version"] != 1 || !data["settings"].is_object() {
        return Err(invalid());
    }
    let rows = data["conversations"].as_array().ok_or_else(invalid)?;
    let mut index = s.archive.lock()?;
    if !index.active.is_empty() || s.jobs.busy(&["storage", "starter", "tune", "delete-model"]) {
        return Err(Fault::new(
            "busy",
            "Wait for chat and setup to finish before importing.",
        ));
    }
    let mut existing = index.ids()?;
    let dir = directory()?;
    store::mkdir(&dir).map_err(|_| store::storage())?;
    let stage = tempfile::tempdir_in(&dir).map_err(|_| store::storage())?;
    let mut staged = BTreeSet::new();
    for item in rows {
        let chat: Chat = serde_json::from_value(item.clone()).map_err(|_| invalid())?;
        chat.validate(&chat.id).map_err(|_| invalid())?;
        if !existing.insert(chat.id.clone()) {
            continue;
        }
        if path(&chat.id)?.is_symlink() {
            return Err(store::storage());
        }
        store::save(&stage.path().join(&chat.id), item)?;
        staged.insert(chat.id);
    }
    let mut moved = vec![];
    let result = (|| {
        for id in &staged {
            let file = path(id)?;
            fs::hard_link(stage.path().join(id), &file).map_err(|_| store::storage())?;
            moved.push(file);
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
    index.prune(settings.value.history_days)?;
    let kept = index.ids()?.intersection(&staged).count();
    drop(index);
    let missing = settings
        .value
        .models
        .iter()
        .filter(|(_, m)| m.api_key.is_empty() && !happy_bot_core::loopback(&m.base_url))
        .map(|(name, _)| name)
        .collect::<Vec<_>>();
    Ok(json!({"ok":true,"conversations_added":kept,"models_needing_keys":missing}))
}
pub(in crate::linux) fn transfer(s: &Session, r: &Input) -> Result {
    if r.method == "GET" {
        export(s)
    } else {
        import(s, &r.body["data"])
    }
}
