//! What Happy Bot's own picture generator needs on disk, and whether this
//! computer can run it (reference `picture_setup.py` `readiness`,
//! `prepare_server` and `download_model`).
//!
//! The folder is the large downloads' `pictures` (`storage::pictures`):
//! `sd-<release>-<build>/sd-server` (the pinned stable-diffusion.cpp build,
//! Vulkan or CPU), `models/<owner>__<repo>/<file>`, `api-key` (0600) and
//! `installed.json` (`{"release","build","model":<list entry>}`), so restarts
//! and moves never depend on the list still offering a model. A file kept by
//! its name alone in `models/` (before repositories) is moved into place
//! instead of downloaded again.
//!
//! `readiness` reads hardware (Vulkan driver, graphics budget, memory, free
//! space) and the folder; it never downloads. `prepare_server` and
//! `download_model` stream pinned assets through `downloads::asset`, which
//! checks size and SHA-256 before publishing, refuses Local Only and stops
//! with the job. Unpacking runs on the blocking pool, refuses unsafe names and
//! more than 2 GiB of content, and publishes the folder by one rename.
use super::{catalog, unit};
use crate::session::{
    Session,
    api::{Fault, Result},
    downloads,
    jobs::Work,
    managed, models, storage, store,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use happy_bot_core::schema::Config;
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

pub(super) const GIB: f64 = 1073741824.;
const DOWNLOADS: &str = "https://github.com/leejet/stable-diffusion.cpp/releases/download";
const MAX_UNPACKED: u64 = 2 * 1024 * 1024 * 1024;

pub(super) fn folder(c: &Config) -> PathBuf {
    storage::pictures(c)
}
/// Whether a model file is in place; a legacy flat copy is moved there.
pub(super) fn present(location: &Path, item: &Value) -> bool {
    let size = item["bytes"].as_u64().unwrap_or(0);
    let target = unit::model_path(location, item);
    if fs::symlink_metadata(&target).is_ok_and(|m| m.is_file() && m.len() == size) {
        return true;
    }
    let Some(name) = target.file_name() else {
        return false;
    };
    let legacy = location.join("models").join(name);
    if fs::symlink_metadata(&legacy).is_ok_and(|m| m.is_file() && m.len() == size)
        && let Some(parent) = target.parent()
        && store::mkdir(parent).is_ok()
        && fs::rename(&legacy, &target).is_ok()
    {
        return true;
    }
    false
}
/// Bytes still to download for a model.
fn missing(entry: &Value, location: &Path) -> u64 {
    entry["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|f| !present(location, f))
        .map(|f| f["bytes"].as_u64().unwrap_or(0))
        .sum()
}
pub(super) fn vulkan() -> bool {
    let library = [
        "/usr/lib",
        "/usr/lib64",
        "/usr/lib/x86_64-linux-gnu",
        "/lib/x86_64-linux-gnu",
        "/usr/local/lib",
    ]
    .iter()
    .any(|d| Path::new(d).join("libvulkan.so.1").exists());
    let drivers = ["/usr/share", "/etc", "/usr/local/share"].iter().any(|b| {
        fs::read_dir(Path::new(b).join("vulkan/icd.d"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.path().extension().is_some_and(|x| x == "json"))
    });
    library && drivers
}
pub(super) fn build_kind() -> &'static str {
    if vulkan() { "vulkan" } else { "cpu" }
}
pub(super) fn ram() -> f64 {
    fs::read_to_string("/proc/meminfo")
        .unwrap_or_default()
        .lines()
        .find_map(|l| {
            l.strip_prefix("MemTotal:")?
                .split_whitespace()
                .next()?
                .parse::<f64>()
                .ok()
        })
        .unwrap_or(0.)
        * 1024.
}
fn free(dir: &Path) -> f64 {
    let existing = dir
        .ancestors()
        .find(|d| d.is_dir())
        .unwrap_or(Path::new("/"));
    nix::sys::statvfs::statvfs(existing).map_or(0., |v| {
        v.blocks_available() as f64 * v.fragment_size() as f64
    })
}
/// The model the installed unit runs, from its `X-HappyBot-Model=`.
pub(super) fn running_model() -> String {
    managed::unit(managed::PICTURES)
        .and_then(|t| managed::setting(&t, "X-HappyBot-Model").map(str::to_owned))
        .unwrap_or_default()
}
fn round1(n: f64) -> f64 {
    (n * 10.).round() / 10.
}
/// What this computer can run, in the reference `readiness` shape.
pub(super) async fn readiness(c: &Config, doc: &Value) -> Result {
    let gpu = models::graphics_budget().await;
    let (location, doc) = (folder(c), doc.clone());
    tokio::task::spawn_blocking(move || {
        let has_vulkan = vulkan();
        let ram = ram();
        let size = catalog::size_of(gpu, has_vulkan);
        let memory = if size == "cpu" { ram } else { gpu } / GIB;
        let free = free(&location);
        let mut models = vec![];
        for entry in catalog::offered(&doc, size) {
            let left = missing(&entry, &location);
            let mut row = json!({"recommended":entry["recommended"].as_array().is_some_and(|r| r.iter().any(|s| s == size)),
                "download_gb":round1(left as f64 / 1e9),"downloaded":left == 0,
                "fits":entry["memory_gib"].as_f64().unwrap_or(f64::MAX) <= memory || entry["offload"] == true});
            for key in ["id", "title", "maker", "about", "edits", "licence", "picture"] {
                row[key] = entry[key].clone();
            }
            models.push(row);
        }
        let running = running_model();
        let best = models.iter().find(|m| m["recommended"] == true);
        let (mut problem, mut warning) = ("", String::new());
        if std::env::consts::ARCH != "x86_64" {
            problem = "Happy Bot's picture generator needs a 64-bit PC (x86_64). Choose an online service instead.";
        } else if size == "cpu" && ram < 16. * GIB {
            problem = "This computer has no graphics card Happy Bot can draw with and less than 16 GB of memory. Choose an online service instead.";
        } else if free < 8. * GIB {
            problem = "There is not enough free space for the picture generator (5 to 30 GB, depending on the model).";
        } else if size == "cpu" {
            warning = format!("No graphics card Happy Bot can draw with was found{}, so pictures are drawn by the processor: each one takes several minutes. An online service is much faster.",
                if has_vulkan { "" } else { " (no Vulkan driver)" });
        }
        let suggestion = best
            .filter(|b| !running.is_empty() && b["id"] != running.as_str() && b["downloaded"] != true)
            .map_or(Value::from(""), |b| b["id"].clone());
        Ok(json!({"ok":problem.is_empty(),"problem":problem,"warning":warning,"size":size,
            "gpu_gib":round1(gpu / GIB),"free_gib":round1(free / GIB),"models":models,
            "installed":managed::unit(managed::PICTURES).is_some(),"model":running,"suggestion":suggestion}))
    })
    .await
    .map_err(|_| store::storage())?
}
/// The folder holding one build's `sd-server`.
pub(super) fn server_folder(location: &Path, release: &str, kind: &str) -> PathBuf {
    location.join(format!("sd-{release}-{kind}"))
}
pub(super) fn record(location: &Path, release: &str, kind: &str, entry: &Value) -> Result<()> {
    store::save(
        &location.join("installed.json"),
        &json!({"release":release,"build":kind,"model":entry}),
    )
}
/// The server's key, made once (0600).
pub(super) fn api_key(location: &Path) -> Result<String> {
    let path = location.join("api-key");
    if let Some(key) = managed::picture_key(Some(&path)) {
        return Ok(key);
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| Fault::failed("Could not make a key."))?;
    let key = URL_SAFE_NO_PAD.encode(bytes);
    store::replace(&path, format!("{key}\n").as_bytes())?;
    Ok(key)
}
fn unpack(archive: &Path, stage: &Path) -> Result<()> {
    let unsafe_name = || {
        Fault::failed("The picture generator's download holds an unsafe file name. Retry setup.")
    };
    let file = fs::File::open(archive).map_err(|_| store::storage())?;
    let mut bundle = zip::ZipArchive::new(file).map_err(|_| unsafe_name())?;
    let mut total = 0u64;
    for i in 0..bundle.len() {
        let mut member = bundle.by_index(i).map_err(|_| unsafe_name())?;
        let name = member.enclosed_name().ok_or_else(unsafe_name)?;
        let target = stage.join(&name);
        if member.is_dir() {
            store::mkdir(&target).map_err(|_| store::storage())?;
            continue;
        }
        if let Some(parent) = target.parent() {
            store::mkdir(parent).map_err(|_| store::storage())?;
        }
        let mut data = Vec::new();
        (&mut member)
            .take(MAX_UNPACKED - total + 1)
            .read_to_end(&mut data)
            .map_err(|_| unsafe_name())?;
        total += data.len() as u64;
        if total > MAX_UNPACKED {
            return Err(unsafe_name());
        }
        let base = name
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mode = if base.starts_with("sd-") || base.contains(".so") {
            0o755
        } else {
            0o644
        };
        fs::write(&target, data)
            .and_then(|_| fs::set_permissions(&target, fs::Permissions::from_mode(mode)))
            .map_err(|_| store::storage())?;
    }
    Ok(())
}
fn find_server(dir: &Path, depth: u8) -> Option<PathBuf> {
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let kind = entry.file_type().ok()?;
        if kind.is_file() && entry.file_name() == "sd-server" {
            return Some(path);
        }
        if kind.is_dir()
            && depth < 4
            && let Some(found) = find_server(&path, depth + 1)
        {
            return Some(found);
        }
    }
    None
}
/// The pinned `sd-server` build, downloaded, checked and unpacked once.
pub(super) async fn prepare_server(
    s: &Session,
    work: &Work,
    location: &Path,
    server: &Value,
    kind: &str,
) -> Result<PathBuf> {
    let release = server["release"].as_str().unwrap_or_default();
    let binary = unit::binary(location, release, kind);
    if binary.is_file() {
        return Ok(binary);
    }
    store::mkdir(location).map_err(|_| store::storage())?;
    let build = &server["builds"][kind];
    let name = build["file"].as_str().unwrap_or_default();
    let temp = tempfile::tempdir_in(location).map_err(|_| store::storage())?;
    let archive = temp.path().join(name);
    downloads::asset(
        s,
        work,
        &format!("{DOWNLOADS}/{release}/{name}"),
        &archive,
        build["bytes"].as_u64().unwrap_or(0),
        build["sha256"].as_str().unwrap_or_default(),
        "Downloading the picture generator",
    )
    .await?;
    work.progress("Unpacking the picture generator", 0, 0)?;
    let (stage, target) = (temp.path().join("server"), binary.clone());
    tokio::task::spawn_blocking(move || -> Result<()> {
        unpack(&archive, &stage)?;
        let found = find_server(&stage, 0).ok_or_else(|| {
            Fault::failed("The picture generator's download has no sd-server program. Retry setup.")
        })?;
        let from = found.parent().ok_or_else(store::storage)?;
        fs::rename(from, target.parent().ok_or_else(store::storage)?).map_err(|_| store::storage())
    })
    .await
    .map_err(|_| store::storage())??;
    Ok(binary)
}
/// Each file of a model, downloaded and checked once.
pub(super) async fn download_model(
    s: &Session,
    work: &Work,
    location: &Path,
    entry: &Value,
) -> Result<()> {
    for item in entry["files"].as_array().into_iter().flatten() {
        let (place, check) = (location.to_owned(), item.clone());
        if tokio::task::spawn_blocking(move || present(&place, &check))
            .await
            .unwrap_or(false)
        {
            continue;
        }
        let target = unit::model_path(location, item);
        // A file of the wrong size is an interrupted copy of our own download.
        if fs::symlink_metadata(&target).is_ok_and(|m| m.is_file()) {
            let _ = fs::remove_file(&target);
        }
        let url = format!(
            "https://huggingface.co/{}/resolve/main/{}",
            item["repo"].as_str().unwrap_or_default(),
            item["path"].as_str().unwrap_or_default()
        );
        let message = format!(
            "Downloading {} ({})",
            entry["title"].as_str().unwrap_or_default(),
            item["role"].as_str().unwrap_or_default().replace('-', " ")
        );
        downloads::asset(
            s,
            work,
            &url,
            &target,
            item["bytes"].as_u64().unwrap_or(0),
            item["sha256"].as_str().unwrap_or_default(),
            &message,
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn unpacking_refuses_escaping_names_and_finds_the_server() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&good).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("build/bin/sd-server", options).unwrap();
        zip.write_all(b"#!/bin/sh\n").unwrap();
        zip.start_file("build/bin/libstable-diffusion.so", options)
            .unwrap();
        zip.write_all(b"lib").unwrap();
        zip.finish().unwrap();
        let stage = dir.path().join("stage");
        unpack(&good, &stage).unwrap();
        let server = find_server(&stage, 0).unwrap();
        assert!(server.ends_with("build/bin/sd-server"));
        assert_eq!(
            fs::metadata(&server).unwrap().permissions().mode() & 0o777,
            0o755
        );
        let bad = dir.path().join("bad.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&bad).unwrap());
        zip.start_file("../escape", options).unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();
        assert!(unpack(&bad, &dir.path().join("other")).is_err());
        assert!(!dir.path().join("escape").exists());
    }
    #[test]
    fn legacy_flat_files_move_into_their_repository_folder() {
        let dir = tempfile::tempdir().unwrap();
        let item = json!({"repo":"owner/repo","path":"sub/weights.gguf","bytes":3});
        fs::create_dir_all(dir.path().join("models")).unwrap();
        fs::write(dir.path().join("models/weights.gguf"), b"abc").unwrap();
        assert!(present(dir.path(), &item));
        assert!(dir.path().join("models/owner__repo/weights.gguf").is_file());
        let entry =
            json!({"files":[item, {"repo":"owner/repo","path":"vae.safetensors","bytes":5}]});
        assert_eq!(missing(&entry, dir.path()), 5);
    }
}
