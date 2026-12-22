//! What the Offline library step offers: folders that already hold archives
//! and the catalog's archives Kiwix publishes. Port of the reference
//! `offline_setup.choices`.
//!
//! `choices` lists the folders `shelf::find_folders` finds, each with its
//! archives, size, whether all of them are in use and whether another updater
//! keeps them. Unless Local Only is on it reads Kiwix's listings for every
//! catalog folder, `LISTING_READS` at a time (one unreadable folder leaves only
//! its offers out and says so), and lists each offer Kiwix publishes with its
//! editions in the chosen language or English, their sizes and builds, whether
//! each fits with `kiwix::FREE_SPACE_MARGIN` to spare and whether it is in use.
//! Recommended offers (`catalog::recommendation`) are taken in catalog order
//! while they fit in `RECOMMEND_SHARE` of the free space, choosing the first
//! edition that fits; an offer already in use or found on disk is never
//! recommended again. The language defaults to the session's (`language_code`).
//! Reads block briefly on directory listings and wait on the network.
use super::{catalog, kiwix, setup::shown, shelf};
use crate::session::{Session, storage};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

const RECOMMEND_SHARE: f64 = 0.4;
const LISTING_READS: usize = 6;

/// The language of the user's session, two or three letters, "en" otherwise.
pub(super) fn language_code() -> String {
    let value = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "en".into());
    let code = value
        .split(['.', '@', '_'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    if !code.is_empty() && code.chars().all(char::is_alphabetic) && code != "c" && code != "posix" {
        code
    } else {
        "en".into()
    }
}

/// Kiwix's listings for `directories`, read a few at a time, and what could
/// not be read.
async fn published(directories: Vec<String>) -> (BTreeMap<String, Arc<kiwix::Listing>>, String) {
    let (mut found, mut problems) = (BTreeMap::new(), vec![]);
    for group in directories.chunks(LISTING_READS) {
        let reads = group
            .iter()
            .map(|d| async move { (d.clone(), kiwix::books(d, false).await) });
        for (directory, result) in futures_util::future::join_all(reads).await {
            match result {
                Ok(listing) => {
                    found.insert(directory, listing);
                }
                Err(e) => problems.push(e),
            }
        }
    }
    let problem = match problems.first() {
        None => String::new(),
        Some(first) if found.is_empty() => first.clone(),
        Some(_) => "Some of Kiwix's lists could not be read, so not every archive is shown.".into(),
    };
    (found, problem)
}
fn offers(
    language: &str,
    published: &BTreeMap<String, Arc<kiwix::Listing>>,
    used: &BTreeSet<String>,
    on_disk: &BTreeSet<String>,
    free: u64,
) -> Vec<Value> {
    let computer = catalog::system();
    let margin = kiwix::FREE_SPACE_MARGIN;
    let mut budget = (free.saturating_sub(margin)).min((free as f64 * RECOMMEND_SHARE) as u64);
    let covers = |books: &BTreeSet<String>, id: &str| {
        books
            .iter()
            .any(|b| catalog::matched(b).is_some_and(|(o, ..)| o.id == id))
    };
    let mut out = vec![];
    for listed in catalog::offers() {
        let Some(listing) = published.get(&listed.directory) else {
            continue;
        };
        let (spoken, found) = catalog::editions(listed, language, listing);
        if found.is_empty() {
            continue;
        }
        let editions: Vec<Value> = found
            .iter()
            .map(|(flavour, book)| {
                let (label, detail) = catalog::flavour(flavour);
                let size = listing[book].size;
                json!({"book":book,"flavour":flavour,"label":label,"detail":detail,"size":size,
                    "build":listing[book].build,"in_use":used.contains(book),"fits":free > size + margin})
            })
            .collect();
        let installed = covers(used, &listed.id);
        let here = covers(on_disk, &listed.id);
        let shown = editions
            .iter()
            .find(|e| e["in_use"] == true)
            .unwrap_or(&editions[0])["book"]
            .clone();
        let mut item = json!({"id":listed.id,"title":listed.title,"description":listed.description,
            "group":listed.group,"language":spoken,"editions":editions,"edition":shown,"installed":installed,
            "on_disk":here && !installed,"recommended":false,"reason":""});
        let reason = if installed || here {
            String::new()
        } else {
            catalog::recommendation(listed, &computer)
        };
        if !reason.is_empty()
            && let Some(choice) = item["editions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["size"].as_u64().unwrap_or(u64::MAX) <= budget)
                .cloned()
        {
            item["recommended"] = true.into();
            item["reason"] = reason.into();
            item["edition"] = choice["book"].clone();
            budget -= choice["size"].as_u64().unwrap_or(0);
        }
        out.push(item);
    }
    out
}
/// What the Offline library step shows (see the module docs).
pub(super) async fn choices(s: &Session, language: &str) -> Value {
    let c = s.settings().value.clone();
    let library = shelf::settings(&c);
    let used: BTreeSet<String> = shelf::in_use(&library)
        .into_iter()
        .map(|a| a.book)
        .collect();
    let found_folders = tokio::task::spawn_blocking({
        let c = c.clone();
        move || shelf::find_folders(&c)
    })
    .await
    .unwrap_or_default();
    let mut found = vec![];
    let mut on_disk = BTreeSet::new();
    for folder in found_folders {
        let books = shelf::newest(&folder);
        on_disk.extend(books.iter().map(|a| a.book.clone()));
        let text = folder.to_string_lossy().into_owned();
        found.push(json!({"id":format!("folder:{text}"),"folder":text,
            "archives":books.iter().map(shown).collect::<Vec<_>>(),
            "size":books.iter().map(|a| a.size).sum::<u64>(),
            "in_use":library.folders.contains(&text) && books.iter().all(|a| used.contains(&a.book)),
            "updated_elsewhere":shelf::updated_elsewhere(&folder)}));
    }
    let own = storage::library(&c);
    let free = shelf::free_space(&own);
    let language = match language.trim().to_lowercase() {
        l if l.is_empty() => language_code(),
        l => l,
    };
    let (offers, languages, problem) = if c.agent.local_only {
        (vec![], vec![], "Local only is on. Use archives on this computer, or turn off Local only to see downloads.".to_owned())
    } else {
        let directories: BTreeSet<String> = catalog::offers()
            .iter()
            .map(|o| o.directory.clone())
            .collect();
        let (published, problem) = published(directories.into_iter().collect()).await;
        let languages = published
            .get("wikipedia")
            .map_or(vec![], |l| catalog::languages(l.keys()));
        (
            offers(&language, &published, &used, &on_disk, free),
            languages,
            problem,
        )
    };
    json!({"ok":true,"found":found,"offers":offers,"groups":catalog::groups(),"language":language,
        "languages":languages,"folder":own,"free":free,"margin":kiwix::FREE_SPACE_MARGIN,"problem":problem})
}
