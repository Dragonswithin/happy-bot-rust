//! Cross-platform boundary for desktop capability discovery and user directories.
//!
//! Callers request installed integrations, folder locations or supported terminals. Linux
//! implements the probes and Windows currently reports unavailable capabilities. The path
//! helpers resolve HOME and XDG for each caller and select the accounting storage anchor
//! when configured. These reads neither start a service nor migrate a storage location.
use std::collections::BTreeMap;
use std::{
    env,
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

pub struct Windows;
impl DesktopPlatform for Windows {
    fn installed_backend(&self, _: Capability) -> Option<&'static str> {
        None
    }
    fn folders(&self, _: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
    fn terminals(&self) -> Vec<&'static str> {
        Vec::new()
    }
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
pub fn config_root() -> PathBuf {
    xdg("XDG_CONFIG_HOME", &home().join(".config"))
}
pub fn data_root() -> PathBuf {
    xdg("XDG_DATA_HOME", &home().join(".local/share")).join("happy-bot")
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "windows")]
pub type Native = Windows;

pub fn accounting_path() -> std::io::Result<PathBuf> {
    use std::{fs, io};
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
