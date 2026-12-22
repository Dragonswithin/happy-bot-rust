//! The applications of the Start menu, for the assistant's application tools.
//!
//! `catalog` reads the list, which holds ordinary programs and those from the
//! Microsoft Store alike. Each is started by its ID, so no command line is
//! ever read or built. `linux/applications.rs` offers the same functions.
//! Reading the list blocks.
use super::{
    catalog::{self, APPLICATIONS},
    com,
    launch::Launch,
};
use crate::applications::Application;
use happy_bot_core::search::Outcome;

/// Everything in the Start menu's list, sorted by lowercase name.
pub fn installed() -> Vec<Application> {
    let _com = com::Apartment::enter();
    let mut found: Vec<_> = catalog::applications()
        .unwrap_or_default()
        .into_iter()
        .map(|(name, id)| Application {
            path: format!("{APPLICATIONS}{id}").into(),
            id,
            name,
            generic: String::new(),
            keywords: String::new(),
            comment: String::new(),
        })
        .collect();
    found.sort_by_key(|app| app.name.to_lowercase());
    found
}
/// Start an application the way the Start menu does.
pub fn launcher(app: &Application) -> Outcome<Launch> {
    Ok(Launch::open(&app.path.to_string_lossy()))
}
