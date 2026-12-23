//! Windows' own parts convert files here, without other programs.
//!
//! The daemon starts itself for each file, so that a harmful one meets a program
//! with little memory that ends afterwards (`happy_bot_platform::documents`). Its
//! error is the failure. `programs.rs` offers the same functions on Linux.
use super::{Change, Fault, Part, Result, gate};
use crate::session::{meaning::text, process};
use happy_bot_platform::documents::{self, Edit, Format, Job, Pages, Sound};
use std::{env, path::Path};
use tokio::process::Command;

/// The formats to convert to. Windows writes no others.
pub(super) const AUDIO_VIDEO: &[&str] = &["mp3", "m4a", "flac", "wav", "mp4"];
pub(super) const IMAGES: &[&str] = &["png", "jpg", "jpeg", "bmp", "tiff", "gif", "ico", "pdf"];
const LARGEST: u64 = 100 * 1024 * 1024;

async fn make(job: &Job, target: &Path, seconds: u64) -> Result<()> {
    let failed = |e| Fault::failed(format!("could not start the conversion: {e}"));
    let order = documents::order(job, target).map_err(failed)?;
    let mut command = Command::new(env::current_exe().map_err(failed)?);
    command.arg(documents::MAKE);
    let out = process::run(&mut command, &order, 64 * 1024, seconds).await?;
    if out.success {
        return Ok(());
    }
    let reason = String::from_utf8_lossy(&out.stderr);
    let reason = match reason.lines().next().unwrap_or_default().trim() {
        "" => "The file could not be converted.",
        reason => reason,
    };
    Err(if out.code == Some(documents::MISSING) {
        Fault::new("unavailable", reason)
    } else {
        Fault::failed(reason)
    })
}
pub(super) async fn convert(source: &Path, to: &str, target: &Path) -> Result<()> {
    let source = source.to_owned();
    if let Some(to) = Format::named(to) {
        return make(&Job::Picture { source, to }, target, 300).await;
    }
    let to = Sound::named(to).ok_or_else(|| Fault::invalid("'to' names no known format"))?;
    make(&Job::Media { source, to }, target, 1800).await
}
pub(super) async fn edit(source: &Path, change: &Change, target: &Path) -> Result<()> {
    let edit = Edit {
        resize: change.resize.clone(),
        turns: (change.rotate.unwrap_or(0) / 90).rem_euclid(4) as u8,
        strip: change.strip,
    };
    let source = source.to_owned();
    make(&Job::Edit { source, edit }, target, 120).await
}
pub(super) async fn join(parts: Vec<Part>, target: &Path) -> Result<()> {
    let pages = parts
        .into_iter()
        .map(|(source, numbers)| Pages {
            source,
            numbers: numbers.map(|all| {
                // A number too large for this is no page of any file.
                all.into_iter()
                    .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
                    .collect()
            }),
        })
        .collect();
    make(&Job::Pages(pages), target, 300).await
}
/// The writing on a picture, in the languages the user has set.
pub(super) async fn read(source: &Path, _: Option<&str>) -> Result<String> {
    let source = source.to_owned();
    let picture = gate::work(move || {
        happy_bot_core::read_regular(&source, LARGEST)
            .map_err(|_| Fault::failed("could not read the picture"))
    })
    .await?;
    text::recognize(&picture).await
}
