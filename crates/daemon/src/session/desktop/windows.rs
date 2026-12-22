//! The app on a Windows desktop.
//!
//! `linux.rs` offers the same functions. The search bar, the tray icon, the
//! shortcut and starting at login come with the app window. Until then nothing
//! is reported as present, and a change says that it is not available.
use super::super::{
    absent::later,
    api::{Input, Result},
};
use serde_json::json;

pub(super) fn running() -> bool {
    false
}
pub(super) fn starts_at_login() -> bool {
    false
}
pub(super) fn login(_: bool) -> Result<()> {
    later()
}
pub(in crate::session) fn repair_login() {}
pub(super) async fn panel(r: &Input) -> Result {
    if r.method == "GET" {
        return Ok(json!({"ok":true,"widgets":[]}));
    }
    later()
}
pub(super) async fn shortcuts(r: &Input) -> Result {
    if r.method == "GET" {
        return Ok(json!({"ok":true,"shortcut":"","panel":false}));
    }
    later()
}
