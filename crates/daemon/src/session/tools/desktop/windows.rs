//! One entry point for the desktop tool owners on Windows: windows and their
//! layouts. `desktop.rs` is its counterpart, with everything a Plasma desktop has.
use super::super::{Session, api::Result};
use super::{all_windows, windows};
use serde_json::Value;

/// Every operation implemented here, for the registry and the dispatcher.
pub(super) fn owns(name: &str) -> bool {
    windows::NAMES.contains(&name) || all_windows::NAMES.contains(&name)
}
pub(super) fn offered(name: &str) -> bool {
    owns(name)
}
/// Nothing here is riskier than the catalog says.
pub(super) async fn classify(_: &str, _: &Value) -> Option<&'static str> {
    None
}
pub(super) async fn run(s: &Session, name: &str, args: &Value) -> Result<String> {
    if windows::NAMES.contains(&name) {
        windows::run(name, args).await
    } else {
        all_windows::run(s, name, args).await
    }
}
/// Reverse a recorded window place (`undo_change`), the only change recorded here.
pub(in super::super) async fn undo(_: &str, data: &Value) -> Result<String> {
    windows::undo_window(data).await
}
