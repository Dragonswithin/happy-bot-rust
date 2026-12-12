//! Bounded, private, crash-safe storage shared by the user session services.
use super::api::{Fault, Result};
use happy_bot_core::read_regular;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
};

pub(super) fn hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut output = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(output, "{b:02x}").expect("String write");
    }
    output
}
pub(super) fn random_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| Fault::failed("Could not allocate an identifier."))?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}
pub(super) fn mkdir(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(dir)
}
pub(super) fn bytes(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    match read_regular(path, limit) {
        Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => Ok(None),
        result => result.map(Some),
    }
}
pub(super) fn json(path: &Path, default: Value) -> Result {
    match bytes(path, 32 * 1024 * 1024).map_err(|_| storage())? {
        None => Ok(default),
        Some(data) => serde_json::from_slice(&data).map_err(|_| {
            Fault::new(
                "storage",
                "Saved data is unreadable. The original file has been kept.",
            )
        }),
    }
}
pub(super) fn storage() -> Fault {
    Fault::new(
        "storage",
        "Check the storage location, permissions and free space.",
    )
}
pub(super) fn save(path: &Path, data: &Value) -> Result<()> {
    let encoded = serde_json::to_vec_pretty(data).map_err(|_| storage())?;
    if encoded.len() > 32 * 1024 * 1024 {
        return Err(Fault::invalid("The saved data would exceed 32 MiB."));
    }
    replace(path, &encoded)
}
pub(super) fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or_else(storage)?;
    mkdir(dir).map_err(|_| storage())?;
    if path.is_symlink() || (path.exists() && !path.is_file()) {
        return Err(Fault::new(
            "storage",
            "Refusing to replace a link or special file.",
        ));
    }
    let temp = dir.join(format!(".{}.part", random_id()?));
    let mut out = fs::OpenOptions::new()
        .mode(0o600)
        .create_new(true)
        .write(true)
        .open(&temp)
        .map_err(|_| storage())?;
    let commit = || -> io::Result<()> {
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&temp, path)?;
        if let Ok(directory) = fs::File::open(dir) {
            let _ = directory.sync_all();
        }
        Ok(())
    };
    commit().map_err(|_| {
        let _ = fs::remove_file(&temp);
        storage()
    })
}
pub(super) fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}
