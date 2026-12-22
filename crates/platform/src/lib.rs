//! Cross-platform boundary for desktop capability discovery and user directories.
//!
//! Callers request installed integrations, folder locations or supported terminals. `linux`
//! and `windows` offer the same functions for private files (`disk`), running programs
//! (`process`) and the session folder (`SessionDir`, read through `Discovery`). Windows has
//! no desktop integration yet and reports those capabilities as unavailable. The path
//! helpers resolve each caller's environment and select the accounting storage anchor when
//! configured. These reads neither start a service nor migrate a storage location.
use happy_bot_core::{MonthlyCosts, read_regular};
use std::collections::BTreeMap;
use std::{
    env, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug)]
pub enum Capability {
    WindowControl,
    DesktopSettings,
    Notifications,
    Clipboard,
    FileSearch,
    Packages,
    SessionService,
    PhoneLink,
}

/// An installed integration is a candidate for a later operation-specific readiness probe.
pub trait DesktopPlatform {
    fn installed_backend(&self, capability: Capability) -> Option<&'static str>;
    fn folders(&self, overrides: &BTreeMap<String, String>) -> BTreeMap<String, String>;
    fn terminals(&self) -> Vec<&'static str>;
}

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}
pub fn xdg(name: &str, fallback: &Path) -> PathBuf {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|v| v.is_absolute())
        .unwrap_or_else(|| fallback.to_owned())
}
/// The user's preferred port, or 0 to let the system choose one.
fn port_for_uid(id: u32) -> u16 {
    u16::try_from(u64::from(id.saturating_sub(1000)) + 19000).unwrap_or(0)
}

pub mod applications;
mod discovery;
pub use discovery::*;
pub mod files;
#[cfg(target_os = "linux")]
mod linux;
pub mod locations;
pub mod quick;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use self::windows::*;

pub fn accounting_path() -> io::Result<PathBuf> {
    use std::fs;
    let base = data_root();
    let original = base.join("spend.json");
    let anchor = base.join(".feature-files/accounting");
    if !original.try_exists()? && !original.is_symlink() {
        match fs::metadata(&anchor) {
            Ok(meta) if meta.is_dir() => return Ok(anchor.join("spend.json")),
            Err(e) if e.kind() == io::ErrorKind::NotFound && !anchor.is_symlink() => {}
            Err(e) => return Err(e),
            _ => return Err(io::Error::other("invalid accounting storage location")),
        }
    }
    Ok(original)
}
/// This month's usage ledger. A ledger that cannot be read is unavailable, not empty.
pub fn monthly_costs() -> MonthlyCosts {
    let (Some(month), Ok(path)) = (local_month(), accounting_path()) else {
        return MonthlyCosts::unavailable();
    };
    match read_regular(&path, 16 * 1024 * 1024) {
        Ok(bytes) => MonthlyCosts::read(&bytes, &month),
        Err(e) if e.kind() == io::ErrorKind::NotFound && !path.is_symlink() => {
            MonthlyCosts::empty()
        }
        Err(_) => MonthlyCosts::unavailable(),
    }
}
