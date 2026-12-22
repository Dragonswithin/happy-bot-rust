//! The app on a Windows desktop.
//!
//! `linux.rs` offers the same functions. The app itself owns the search bar,
//! the tray icon and the shortcut (`ui.search_shortcut`), because Windows sends
//! a shortcut to the program that registered it. So there is no panel to
//! change here. `platform::login` keeps the entry that starts the app at login.
use super::super::{
    absent::later,
    api::{Fault, Input, Result},
    platform::{
        self,
        login::{self as entry, Login},
    },
};
use serde_json::json;
use std::{fs::OpenOptions, path::PathBuf};

/// The app keeps its lock file open for writing, and Windows lets nobody else
/// do that at the same time. A file left behind by a crash can be opened.
pub(super) fn running() -> bool {
    const IN_USE: i32 = 32;
    OpenOptions::new()
        .write(true)
        .open(platform::runtime_root().join("app.lock"))
        .is_err_and(|e| e.raw_os_error() == Some(IN_USE))
}
fn app() -> Option<PathBuf> {
    let bin = std::env::current_exe().ok()?;
    let app = bin.parent()?.parent()?.join("libexec/happy-bot-ui.exe");
    platform::disk::canonicalize(&app).ok()
}
pub(super) fn starts_at_login() -> bool {
    entry::state().is_ok_and(|v| v == Login::On)
}
pub(super) fn login(enable: bool) -> Result<()> {
    let failed = |_| Fault::failed("Windows did not save the login setting.");
    if !enable {
        return entry::disable().map_err(failed);
    }
    if entry::state().map_err(failed)? == Login::TurnedOff {
        return Err(Fault::denied(
            "Happy Bot is turned off in Windows Settings > Apps > Startup. Turn it on there.",
        ));
    }
    let app = app().ok_or_else(|| Fault::failed("Could not locate the app."))?;
    entry::enable(&app, "start").map_err(failed)
}
/// An update may have moved the app. The entry then names the new place.
pub(in crate::session) fn repair_login() {
    if starts_at_login()
        && let Some(app) = app()
        && entry::enable(&app, "start").is_err()
    {
        eprintln!("The Happy Bot login entry could not be updated.");
    }
}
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
