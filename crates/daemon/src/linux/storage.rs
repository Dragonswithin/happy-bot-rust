//! Where Happy Bot keeps its files, and the `/storage` routes that change it.
//!
//! Two owners share these routes. The large downloads (chat models, offline
//! archives and picture models) follow the `storage` settings section and move
//! in the background while the daemon runs (`relocate`). The smaller feature
//! stores listed in `platform::locations` (history, search index, voices and
//! service data) are recorded in `feature-locations.json` and moved by
//! `features::apply` before the daemon opens any store. `settings` and
//! `session` only report their fixed folders.
//!
//! Layout matches the reference `download_storage.py`: an empty choice keeps
//! archives in `<data>/library` and engines in `<data>/features/{local-chat,
//! pictures}`. A chosen folder holds `<folder>/{library,local-chat,pictures}`.
//! Archives in a legacy `wikipedia` folder beside `library` keep that folder in
//! use until a move gathers them into `library`.
//!
//! A destination must be an absolute folder the user can write, outside every
//! private Happy Bot root and every folder a sync client uploads. Removable and
//! network drives are allowed with a warning. `drives` measures SSD read
//! speed for the setup wizard. Every check here is read-only.
mod drives;
mod features;
mod moving;
mod relocate;

use super::{
    Session,
    api::{self, Fault, Input, Result},
    platform::{self, locations},
    store,
};
use happy_bot_core::schema::{Config, Storage};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// The large-download categories, with `large_downloads` meaning all three.
const DOWNLOADS: [&str; 3] = ["models", "archives", "pictures"];
const NETWORK: &[&str] = &[
    "nfs",
    "nfs4",
    "cifs",
    "smb3",
    "smbfs",
    "sshfs",
    "fuse.sshfs",
    "davfs",
    "fuse.davfs2",
    "fuse.rclone",
    "9p",
    "ceph",
    "glusterfs",
    "fuse.glusterfs",
];

fn solid(block: &Path, depth: u8) -> bool {
    if depth > 10 {
        return false;
    }
    let devices: Vec<_> = fs::read_dir(block.join("slaves"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|v| v.path())
        .collect();
    if !devices.is_empty() {
        return devices.iter().all(|p| solid(p, depth + 1));
    }
    let Some(dev) = fs::canonicalize(block).ok() else {
        return false;
    };
    let parent = if dev.join("partition").is_file() {
        dev.parent().unwrap_or(&dev)
    } else {
        &dev
    };
    if parent.starts_with("/sys/devices/virtual") {
        return false;
    }
    fs::read_to_string(parent.join("queue/rotational")).is_ok_and(|s| s.trim() == "0")
}
/// Whether every block device backing `dir` is non-rotating. Reads sysfs only.
pub(super) fn solid_state(dir: &Path) -> bool {
    let Ok(meta) = dir.metadata() else {
        return false;
    };
    let id = meta.dev();
    let path = format!(
        "/sys/dev/block/{}:{}",
        nix::sys::stat::major(id),
        nix::sys::stat::minor(id)
    );
    solid(Path::new(&path), 0)
}

fn base() -> PathBuf {
    platform::data_root()
}
/// The nearest existing ancestor, so free space and permissions can be read
/// for a folder that will be created.
fn existing(dir: &Path) -> &Path {
    dir.ancestors()
        .find(|d| d.is_dir())
        .unwrap_or(Path::new("/"))
}
/// Free bytes available to the user on the volume that will hold `dir`.
fn free(dir: &Path) -> u64 {
    nix::sys::statvfs::statvfs(existing(dir)).map_or(0, |v| {
        v.blocks_available().saturating_mul(v.fragment_size())
    })
}
/// The saved choice for one category, falling back to the shared folder.
fn raw<'a>(c: &'a Storage, kind: &str) -> &'a str {
    match kind {
        "models" => c.models.as_deref(),
        "archives" => c.archives.as_deref(),
        "pictures" => c.pictures.as_deref(),
        _ => None,
    }
    .unwrap_or(&c.large_downloads)
}
/// Where a category's downloads go under the given settings. For archives this
/// is always `library`, never the legacy `wikipedia` folder.
fn selected(c: &Storage, kind: &str) -> PathBuf {
    let choice = raw(c, kind);
    let mut dir = if choice.is_empty() {
        base()
    } else {
        PathBuf::from(choice)
    };
    if choice.is_empty() && matches!(kind, "models" | "pictures") {
        dir.push("features")
    }
    match kind {
        "models" => dir.join("local-chat"),
        "pictures" => dir.join("pictures"),
        "archives" => dir.join("library"),
        _ => dir,
    }
}
/// The archives Happy Bot downloaded into `dir`, finished or partial.
fn archives(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| t.is_file())
                && e.file_name()
                    .to_str()
                    .is_some_and(|s| s.ends_with(".zim") || s.ends_with(".zim.partial"))
        })
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}
/// The folder the offline library reads, including the legacy `wikipedia` one.
pub(super) fn library(c: &Config) -> PathBuf {
    let dir = selected(&c.storage, "archives");
    let old = dir.with_file_name("wikipedia");
    if archives(&old).is_empty() { dir } else { old }
}
/// The current folder of one category, as every feature should ask for it.
fn folder(c: &Config, kind: &str) -> PathBuf {
    if kind == "archives" {
        library(c)
    } else {
        selected(&c.storage, kind)
    }
}
/// Where the picture generator and its models live (`<choice>/pictures`).
pub(super) fn pictures(c: &Config) -> PathBuf {
    folder(c, "pictures")
}
fn expand(raw: &str) -> PathBuf {
    if let Some(p) = raw.strip_prefix("~/") {
        platform::home().join(p)
    } else if raw == "~" {
        platform::home()
    } else {
        PathBuf::from(raw)
    }
}
/// Whether a Nextcloud, ownCloud, Syncthing or Dropbox client uploads `dir`,
/// according to the clients' own settings files.
fn synced(dir: &Path) -> bool {
    let home = platform::home();
    let read = |path: &str| {
        store::bytes(&home.join(path), 4 * 1024 * 1024)
            .ok()
            .flatten()
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default()
    };
    let mut dirs = vec![];
    for path in [
        ".config/Nextcloud/nextcloud.cfg",
        ".config/ownCloud/owncloud.cfg",
        ".var/app/com.nextcloud.desktopclient.nextcloud/config/Nextcloud/nextcloud.cfg",
    ] {
        dirs.extend(read(path).lines().filter_map(|l| {
            let (key, value) = l.split_once('=')?;
            key.ends_with("localPath").then(|| expand(value.trim()))
        }));
    }
    for path in [
        ".config/syncthing/config.xml",
        ".local/state/syncthing/config.xml",
    ] {
        if let Ok(doc) = roxmltree::Document::parse(&read(path)) {
            dirs.extend(
                doc.descendants()
                    .filter(|e| e.has_tag_name("folder"))
                    .filter_map(|e| e.attribute("path").map(expand)),
            );
        }
    }
    if let Ok(Value::Object(info)) = serde_json::from_str(&read(".dropbox/info.json")) {
        dirs.extend(info.values().filter_map(|e| e["path"].as_str().map(expand)))
    }
    dirs.iter().any(|p| {
        p.is_absolute()
            && (dir.starts_with(p) || p.canonicalize().is_ok_and(|real| dir.starts_with(real)))
    })
}
/// Validate a destination without changing anything. Returns the reference
/// `{ok, folder, free, problem, warning}` shape with the canonical folder, or a
/// fault whose message the settings page shows as the problem.
fn checked(c: &Config, kind: &str, text: &str) -> Result {
    let v = text.trim();
    if v.is_empty() {
        return Ok(json!({"ok":true,"folder":"","free":free(&base()),"warning":"","problem":""}));
    }
    let dir = expand(v);
    if !dir.is_absolute()
        || dir.components().any(|c| c == Component::ParentDir)
        || v.chars().any(char::is_control)
        || v.len() > 4096
    {
        return Err(Fault::invalid("Choose a folder on this computer."));
    }
    let ancestor = dir
        .ancestors()
        .find(|d| d.exists() || d.is_symlink())
        .ok_or_else(store::storage)?;
    if !ancestor.is_dir() {
        return Err(Fault::invalid("That is a file, not a folder."));
    }
    let rest = dir.strip_prefix(ancestor).map_err(|_| store::storage())?;
    // `join("")` would append a trailing separator to an existing folder.
    let real = ancestor.canonicalize().map_err(|_| store::storage())?;
    let dest = if rest.as_os_str().is_empty() {
        real
    } else {
        real.join(rest)
    };
    let leaf = if locations::known(kind) {
        dest.join(format!("HappyBotData-{}", platform::uid()))
            .join(kind)
    } else {
        dest.clone()
    };
    let mut private = platform::files::private_roots();
    private.push(locations::state_file());
    if ["/proc", "/dev", "/sys"]
        .iter()
        .any(|r| dest.starts_with(r))
        || private
            .iter()
            .any(|root| dest.starts_with(root) || root.starts_with(&leaf))
    {
        return Err(Fault::denied(
            "Happy Bot keeps this location private. Choose another folder.",
        ));
    }
    if locations::known(kind)
        && DOWNLOADS
            .iter()
            .any(|k| dest.starts_with(folder(c, k)) || dest.starts_with(selected(&c.storage, k)))
    {
        return Err(Fault::denied(
            "Choose a folder outside Happy Bot’s existing stores.",
        ));
    }
    if synced(&leaf) {
        return Err(Fault::denied(
            "A sync client uploads this folder, so large downloads there would be copied to the cloud. Choose a folder outside it.",
        ));
    }
    if !drives::writable(existing(&dest)) {
        return Err(Fault::denied(
            "Happy Bot cannot write there. Choose a folder in your home or on a drive you own.",
        ));
    }
    let mount = drives::mount(existing(&dest));
    let warning = if NETWORK.contains(&mount.kind.as_str()) {
        "Files stored on this network drive are unavailable when it is disconnected."
    } else if mount.dir.starts_with("/run/media")
        || mount.dir.starts_with("/media")
        || mount.removable()
    {
        "Files stored on this removable drive are unavailable when it is unplugged."
    } else {
        ""
    };
    Ok(json!({"ok":true,"folder":dest,"free":free(&dest),"problem":"","warning":warning}))
}
/// Bytes currently held by one category, or by all three for `large_downloads`.
fn used(c: &Config, kind: &str) -> u64 {
    let mut bytes = 0u64;
    for k in DOWNLOADS {
        if kind == "large_downloads" || kind == k {
            let dir = folder(c, k);
            if k == "archives" {
                for p in archives(&dir) {
                    bytes = bytes.saturating_add(moving::size(&p))
                }
            } else {
                bytes = bytes.saturating_add(moving::size(&dir))
            }
        }
    }
    bytes
}
fn status(s: &Session, kind: &str) -> Result {
    if matches!(kind, "settings" | "session") {
        let path = if kind == "settings" {
            platform::config_root().join("happy-bot")
        } else {
            platform::runtime_root()
        };
        return Ok(json!({"ok":true,"readonly":true,"paths":[path],"recommended_paths":[path]}));
    }
    if locations::known(kind) {
        return features::describe(kind);
    }
    let settings = s.settings();
    let c = &settings.value;
    let path = folder(c, kind);
    let default = folder(&Config::default(), kind);
    let value = raw(&c.storage, kind);
    let check = checked(c, kind, value).unwrap_or_else(|e| json!({"warning":e.message}));
    let mut progress = s.jobs.status("storage");
    if progress["state"] == "working" {
        progress["state"] = "moving".into()
    }
    Ok(
        json!({"ok":true,"folder":value,"paths":[path],"recommended_paths":[default],
        "default_folder":default,"free":free(&path),"used_bytes":used(c, kind),
        "warning":check["warning"],"library":library(c),"local_chat":folder(c,"models"),
        "move":progress}),
    )
}
fn category(r: &Input) -> Result<String> {
    let kind = match r.arg("kind") {
        "" => "large_downloads",
        v => v,
    };
    if matches!(
        kind,
        "settings" | "session" | "models" | "pictures" | "archives" | "large_downloads"
    ) || locations::known(kind)
    {
        Ok(kind.to_owned())
    } else {
        Err(Fault::invalid("Unknown storage location."))
    }
}
/// `GET /storage`, `POST /storage`, `/storage/check`, `/storage/cancel` and
/// `/storage/ssds`. See the reference `storage_routes.py` for the wire shapes.
pub(super) async fn route(s: Arc<Session>, r: &Input) -> Result {
    if r.path == "/storage/ssds" {
        return drives::test(s).await;
    }
    let kind = category(r)?;
    if r.path == "/storage/cancel" {
        s.jobs.cancel("storage");
    }
    if r.method == "GET" || r.path == "/storage/cancel" {
        return api::blocking(move || status(&s, &kind)).await;
    }
    let text = r.body["folder"]
        .as_str()
        .ok_or_else(|| Fault::invalid("Choose a folder."))?
        .to_owned();
    if matches!(kind.as_str(), "settings" | "session") {
        return Err(Fault::denied("This folder is read-only."));
    }
    let settings = s.settings();
    let key = kind.clone();
    let result = api::blocking(move || checked(&settings.value, &key, &text)).await;
    if r.path == "/storage/check" {
        return Ok(result.unwrap_or_else(
            |e| json!({"ok":false,"folder":"","free":0,"warning":"","problem":e.message,"error":e.message}),
        ));
    }
    let value = result.map_err(|e| Fault::invalid(e.message))?["folder"]
        .as_str()
        .ok_or_else(store::storage)?
        .to_owned();
    if locations::known(&kind) {
        return api::blocking(move || features::schedule(&kind, &value))
            .await
            .map(|m| json!({"ok":true,"move":m}));
    }
    relocate::start(s, kind, value).map(|m| json!({"ok":true,"move":m}))
}
/// Apply feature moves scheduled for this start. Runs before any store opens
/// and never fails the start: problems are saved for the storage screen.
pub(super) fn before_start(c: &Config) {
    if let Err(e) = features::apply(c) {
        eprintln!("Could not apply storage choices. {}", e.message);
    }
}
