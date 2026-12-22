//! The installed applications, as the assistant's application tools see them.
//!
//! The system's own module (`linux/applications.rs`, `windows/applications.rs`)
//! reads the list and prepares a start; this one holds what both share. It is
//! kept apart from the narrower list of the search, `quick`.
#[cfg(target_os = "linux")]
pub use super::linux::applications::*;
#[cfg(windows)]
pub use super::windows::applications::*;
use std::path::PathBuf;

/// One launchable application. `id` is the desktop ID including `.desktop` on
/// Linux and the ID of the Start menu on Windows, where `path` holds the address
/// that starts it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub id: String,
    pub name: String,
    pub generic: String,
    pub keywords: String,
    pub comment: String,
    pub path: PathBuf,
}

/// Best matches for `query`, strongest first: exact name or ID, name prefix, then
/// every word somewhere in the name, generic name, keywords or ID.
pub fn matching<'a>(query: &str, apps: &'a [Application]) -> Vec<&'a Application> {
    let text = query.trim().to_lowercase();
    if text.is_empty() {
        return Vec::new();
    }
    let exact: Vec<_> = apps
        .iter()
        .filter(|app| {
            let id = app.id.to_lowercase();
            app.name.to_lowercase() == text || id.strip_suffix(".desktop").unwrap_or(&id) == text
        })
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let prefix: Vec<_> = apps
        .iter()
        .filter(|app| app.name.to_lowercase().starts_with(&text))
        .collect();
    if !prefix.is_empty() {
        return prefix;
    }
    apps.iter()
        .filter(|app| {
            let hay =
                format!("{} {} {} {}", app.name, app.generic, app.keywords, app.id).to_lowercase();
            text.split_whitespace().all(|word| hay.contains(word))
        })
        .collect()
}
