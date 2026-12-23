//! One entry point for the desktop tool owners: windows and their layouts,
//! workspaces, panels and widgets, GUI control, application commands, screen,
//! browser and notifications.
//!
//! `offered` decides which of these the registry advertises: all of them,
//! matching the reference, except the notification tools, which need the
//! running watcher (`notices::ready`). Each capability is checked when a tool
//! runs and reports unavailable on desktops without KWin, Plasma scripting,
//! AT-SPI, the portal or the program it needs. `classify` raises a call's risk
//! to `danger` before approval for the reference's per-call cases (GUI
//! presses, keys, typing and notification buttons). `run` dispatches to the
//! owning module. Undo of window places and added widgets is `undo`.
use super::super::{Session, api::Result, notices};
use super::{
    all_windows, app_commands, browser, gui, notifications, panels, screen, widgets, windows,
    workspace,
};
use serde_json::Value;

/// Every operation implemented here, for the registry and the dispatcher.
pub(super) fn owns(name: &str) -> bool {
    [
        windows::NAMES,
        all_windows::NAMES,
        workspace::NAMES,
        panels::NAMES,
        widgets::NAMES,
        gui::NAMES,
        app_commands::NAMES,
        screen::NAMES,
        browser::NAMES,
        notifications::NAMES,
    ]
    .iter()
    .any(|names| names.contains(&name))
}
pub(super) fn offered(name: &str) -> bool {
    owns(name) && (!notifications::NAMES.contains(&name) || notices::ready())
}
/// The call's risk on what can be known before approval, or `None` for the catalog's.
pub(super) async fn classify(name: &str, args: &Value) -> Option<&'static str> {
    if gui::NAMES.contains(&name) {
        gui::classify(name, args).await
    } else if app_commands::NAMES.contains(&name) {
        app_commands::classify(name, args).await
    } else if name == "open_notification" {
        notifications::classify(args)
    } else {
        None
    }
}
pub(super) async fn run(s: &Session, name: &str, args: &Value) -> Result<String> {
    if windows::NAMES.contains(&name) {
        windows::run(name, args).await
    } else if workspace::NAMES.contains(&name) {
        workspace::run(name, args).await
    } else if all_windows::NAMES.contains(&name) {
        all_windows::run(s, name, args).await
    } else if panels::NAMES.contains(&name) {
        panels::run(name, args).await
    } else if widgets::NAMES.contains(&name) {
        widgets::run(s, name, args).await
    } else if gui::NAMES.contains(&name) {
        gui::run(name, args).await
    } else if app_commands::NAMES.contains(&name) {
        app_commands::run(name, args).await
    } else if screen::NAMES.contains(&name) {
        screen::run(s, name, args).await
    } else if browser::NAMES.contains(&name) {
        browser::run(name, args).await
    } else {
        notifications::run(name, args).await
    }
}
/// Reverse a recorded window place or added widget (`undo_change`).
pub(in super::super) async fn undo(kind: &str, data: &Value) -> Result<String> {
    if kind == "window" {
        windows::undo_window(data).await
    } else {
        widgets::remove_widget(&serde_json::json!({"id": data["id"]})).await
    }
}
