//! The applications and settings pages a search can find on Windows.
//!
//! `linux/catalog.rs` offers the same functions to the shared `quick` module.
//! The Start menu is not read yet, so the catalog is empty.
use crate::quick::Entry;
use happy_bot_core::search::{Action, Outcome, Problem};
use std::process::Command;

pub(crate) fn catalog() -> Vec<Entry> {
    Vec::new()
}
/// The command for an entry that is still in the catalog.
pub(crate) fn start(_: &Action) -> Outcome<Command> {
    Err(Problem::invalid(
        "That shortcut is unavailable. Search again.",
    ))
}
