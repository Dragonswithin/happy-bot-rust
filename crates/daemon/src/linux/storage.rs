//! Download locations, media identification, and explicit storage management.
use std::{fs, os::unix::fs::MetadataExt, path::Path};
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
