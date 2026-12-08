//! Operating-system capabilities and discovery of the current desktop session.
use serde_json::{Value, json};
use std::{
    env, fs,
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
    fn folders(&self, overrides: &Value) -> Value;
    fn terminals(&self) -> Vec<&'static str>;
}

pub struct Windows;
impl DesktopPlatform for Windows {
    fn installed_backend(&self, _: Capability) -> Option<&'static str> {
        None
    }
    fn folders(&self, _: &Value) -> Value {
        json!({})
    }
    fn terminals(&self) -> Vec<&'static str> {
        Vec::new()
    }
}

pub fn home() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}
pub fn xdg(name: &str, fallback: &Path) -> PathBuf {
    env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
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

pub fn accounting_path() -> PathBuf {
    let base = data_root();
    let original = base.join("spend.json");
    let anchor = base.join(".feature-files/accounting");
    if !original.exists() && (anchor.is_symlink() || anchor.is_dir()) {
        anchor.join("spend.json")
    } else {
        original
    }
}
pub fn monthly_costs() -> Value {
    let Ok(text) = fs::read(accounting_path()) else {
        return Value::Null;
    };
    let Ok(ledger) = serde_json::from_slice::<Value>(&text) else {
        return Value::Null;
    };
    #[cfg(target_os = "linux")]
    if let Ok(month) = std::process::Command::new("date").arg("+%Y-%m").output() {
        return ledger[String::from_utf8_lossy(&month.stdout).trim()].clone();
    }
    Value::Null
}
