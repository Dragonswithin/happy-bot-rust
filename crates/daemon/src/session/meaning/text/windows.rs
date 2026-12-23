//! Windows' own readers for PDF files and pictures.
//!
//! The daemon starts itself for each file, so that a harmful one meets a program
//! that holds nothing and has little memory (`happy_bot_platform::documents`).
//! `process::run` bounds its output and time. `programs.rs` offers the same
//! functions on Linux.
use super::unreadable;
use crate::session::{
    api::{Fault, Result},
    process,
};
use happy_bot_platform::documents::{self, Part};
use std::env;
use tokio::process::Command;

/// What the reader finds in `bytes`, or nothing if it refuses them.
async fn read(part: Part, bytes: &[u8], max: usize, seconds: u64) -> Result<Option<Vec<u8>>> {
    let own = env::current_exe().map_err(|_| unreadable())?;
    let mut command = Command::new(own);
    command.args(documents::arguments(part));
    let out = process::run(&mut command, bytes, max, seconds).await?;
    if out.code == Some(documents::NO_RECOGNITION) {
        return Err(Fault::new(
            "unavailable",
            "Windows cannot read text in pictures in any of your languages. Add a language with text recognition in Settings, under Language & region.",
        ));
    }
    Ok(out.success.then_some(out.stdout))
}
/// The text a PDF file contains, at most `max` bytes, with a form feed after each
/// page. Nothing if the file cannot be read.
pub(in crate::session) async fn pdf_text(
    pdf: &[u8],
    max: usize,
    seconds: u64,
) -> Result<Option<Vec<u8>>> {
    read(Part::Text, pdf, max, seconds).await
}
async fn writing(part: Part, bytes: &[u8]) -> Result<String> {
    let text = read(part, bytes, 8 * 1024 * 1024, 180)
        .await?
        .ok_or_else(unreadable)?;
    Ok(String::from_utf8_lossy(&text).trim().into())
}
/// The writing on a picture.
pub(in crate::session) async fn recognize(bytes: &[u8]) -> Result<String> {
    writing(Part::Picture, bytes).await
}
/// The writing on a picture of page `number`, counted from 1.
pub(super) async fn scan(pdf: &[u8], number: usize) -> Result<String> {
    let number = u32::try_from(number).map_err(|_| unreadable())?;
    writing(Part::Page(number), pdf).await
}
