//! The programs that convert files on Linux: ImageMagick (`magick`) for pictures,
//! `ffmpeg` for sound and video, Poppler's `pdfunite` and `pdfseparate`, and
//! `tesseract`.
//!
//! A missing program is reported as unavailable by name; a program's own error is
//! the failure. `windows.rs` offers the same functions.
use super::{Change, Fault, Part, Result, gate};
use std::{fs, path::Path};

/// The formats to convert to.
pub(super) const AUDIO_VIDEO: &[&str] = &[
    "mp3", "flac", "ogg", "opus", "wav", "m4a", "aac", "mp4", "mkv", "webm", "mov", "avi", "gif",
];
pub(super) const IMAGES: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "avif", "tiff", "bmp", "heic", "pdf", "ico",
];

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
/// Run `program`, which writes the file named by its last argument.
async fn produce(target: &Path, program: &str, mut args: Vec<String>, seconds: u64) -> Result<()> {
    args.push(text(target));
    gate::checked(program, &args, seconds).await?;
    if !target.exists() {
        return Err(Fault::failed(format!(
            "{program} did not write an output file"
        )));
    }
    Ok(())
}
pub(super) async fn convert(source: &Path, to: &str, target: &Path) -> Result<()> {
    let from = source
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if IMAGES.contains(&to) && (!AUDIO_VIDEO.contains(&from.as_str()) || from == "gif") {
        produce(target, "magick", vec![text(source)], 300).await
    } else {
        let args = ["-hide_banner", "-loglevel", "error", "-nostdin", "-i"]
            .iter()
            .map(|s| s.to_string())
            .chain([text(source)])
            .collect();
        produce(target, "ffmpeg", args, 1800).await
    }
}
pub(super) async fn edit(source: &Path, change: &Change, target: &Path) -> Result<()> {
    let mut args = vec![text(source)];
    if let Some(size) = &change.resize {
        args.extend(["-resize".into(), size.clone()]);
    }
    if let Some(turn) = change.rotate {
        args.extend(["-rotate".into(), turn.to_string()]);
    }
    if change.strip {
        args.push("-strip".into());
    }
    produce(target, "magick", args, 120).await
}
pub(super) async fn join(parts: Vec<Part>, target: &Path) -> Result<()> {
    let scratch = tempfile::tempdir()
        .map_err(|e| Fault::failed(format!("could not prepare the pages: {e}")))?;
    let mut files = vec![];
    for (source, pages) in &parts {
        let Some(pages) = pages else {
            files.push(text(source));
            continue;
        };
        for page in pages {
            let file = text(&scratch.path().join(format!("{page:05}.pdf")));
            let n = page.to_string();
            gate::checked(
                "pdfseparate",
                &["-f", &n, "-l", &n, &text(source), &file],
                120,
            )
            .await?;
            files.push(file);
        }
    }
    if let [single] = files.as_slice() {
        return fs::copy(single, target)
            .map(drop)
            .map_err(|e| Fault::failed(e.to_string()));
    }
    produce(target, "pdfunite", files, 300).await
}
/// The writing on a picture.
pub(super) async fn read(source: &Path, language: Option<&str>) -> Result<String> {
    let language = language.unwrap_or("eng");
    if !language.replace('+', "").chars().all(char::is_alphabetic) || language == "+" {
        return Err(Fault::invalid(
            "'language' must be a tesseract language code such as eng or deu",
        ));
    }
    gate::checked(
        "tesseract",
        &[text(source).as_str(), "-", "-l", language],
        120,
    )
    .await
}
