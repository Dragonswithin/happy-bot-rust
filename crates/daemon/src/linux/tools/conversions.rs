//! Conversions that make new files from pictures, sound, video and PDFs, and text from pictures.
//!
//! Port of `convert_file`, `edit_images`, `pdf_pages` and `text_from_image`
//! from Happy Bot KDE `tools/documents.py`. Inputs are never changed and no
//! existing file is replaced: each program writes into a private staging
//! folder beside the target and the result is published under a name that
//! must still be free (`transfer::publish_new`), then journalled as
//! `output_created` so undo moves it to the trash. Programs: ImageMagick
//! (`magick`) for pictures, `ffmpeg` for sound and video, poppler's
//! `pdfunite` and `pdfseparate`, and `tesseract`. A missing program is
//! reported as unavailable by name; a program's own error is the failure.
//!
//! Blocking: programs are awaited with the reference's timeouts (2 to 30
//! minutes) and killed with their process group on timeout or cancellation.
use super::{
    Fault, Result, Value, gate,
    outputs::{created, existing, new_output},
    paths, required, transfer,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const NAMES: &[&str] = &[
    "convert_file",
    "edit_images",
    "pdf_pages",
    "text_from_image",
];
const AUDIO_VIDEO: &[&str] = &[
    "mp3", "flac", "ogg", "opus", "wav", "m4a", "aac", "mp4", "mkv", "webm", "mov", "avi", "gif",
];
const IMAGES: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "avif", "tiff", "bmp", "heic", "pdf", "ico",
];
const MAX_PAGES: usize = 2000;

/// Run `program` writing into a staged copy of `target`, then publish it.
async fn produce(target: &Path, program: &str, args: Vec<String>, seconds: u64) -> Result<()> {
    let parent = target.parent().unwrap_or(Path::new("/")).to_path_buf();
    let room = gate::work(move || {
        transfer::staging(&parent, ".happy-bot-output-")
            .map_err(|e| Fault::failed(format!("could not prepare the output: {e}")))
    })
    .await?;
    let pending = room.join(target.file_name().unwrap_or_default());
    let mut full = args;
    full.push(pending.to_string_lossy().into_owned());
    let result = match gate::checked(program, &full, seconds).await {
        Ok(_) if pending.exists() => transfer::publish_new(&pending, target),
        Ok(_) => Err(Fault::failed(format!(
            "{program} did not write an output file"
        ))),
        Err(e) => Err(e),
    };
    let _ = fs::remove_dir_all(&room);
    result
}
fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}
fn pages(text: &str) -> Result<Vec<usize>> {
    let invalid = || Fault::invalid("'pages' must look like 1-3,5");
    let mut found = vec![];
    for part in text.replace(' ', "").split(',') {
        let (first, last) = part.split_once('-').unwrap_or((part, ""));
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(first) || !last.is_empty() && !digits(last) {
            return Err(invalid());
        }
        let first: usize = first.parse().map_err(|_| invalid())?;
        let last: usize = if last.is_empty() {
            first
        } else {
            last.parse().map_err(|_| invalid())?
        };
        if last.saturating_sub(first) + found.len() > MAX_PAGES {
            return Err(Fault::invalid(format!("Choose at most {MAX_PAGES} pages.")));
        }
        found.extend(first..=last);
    }
    Ok(found)
}
fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
async fn convert(ws: &str, args: &Value) -> Result<String> {
    let source = existing(ws, required(args, "path")?)?;
    let to = args["to"].as_str().unwrap_or("").to_lowercase();
    let to = to.trim_start_matches('.');
    if !AUDIO_VIDEO.contains(&to) && !IMAGES.contains(&to) {
        let mut all: Vec<_> = AUDIO_VIDEO.iter().chain(IMAGES).copied().collect();
        all.sort_unstable();
        return Err(Fault::invalid(format!(
            "'to' must be one of {}",
            all.join(", ")
        )));
    }
    let target = match args["output"].as_str().filter(|s| !s.trim().is_empty()) {
        Some(raw) => paths::path(ws, raw)?,
        None => source.with_extension(to),
    };
    paths::checked(&target, false)?;
    new_output(&target)?;
    let from = extension(&source);
    if IMAGES.contains(&to) && (!AUDIO_VIDEO.contains(&from.as_str()) || from == "gif") {
        produce(&target, "magick", vec![text(&source)], 300).await?;
    } else {
        let args = ["-hide_banner", "-loglevel", "error", "-nostdin", "-i"]
            .iter()
            .map(|s| s.to_string())
            .chain([text(&source)])
            .collect();
        produce(&target, "ffmpeg", args, 1800).await?;
    }
    created(
        "convert_file",
        &target,
        &format!("Converted {} to", name(&source)),
    )
}
async fn edit_images(ws: &str, args: &Value) -> Result<String> {
    let mut sources = vec![];
    for item in args["paths"].as_array().into_iter().flatten() {
        sources.push(existing(ws, item.as_str().unwrap_or(""))?);
    }
    if sources.is_empty() {
        return Err(Fault::invalid("'paths' must list at least one picture"));
    }
    let mut operations: Vec<String> = vec![];
    if !args["resize"].is_null() {
        let size = args["resize"].as_str().unwrap_or("");
        let digits = size.replace(['%', 'x'], "");
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Fault::invalid(
                "'resize' must look like 50% or 1920x or 800x600",
            ));
        }
        operations.extend(["-resize".into(), size.into()]);
    }
    if !args["rotate"].is_null() {
        let turn = args["rotate"]
            .as_i64()
            .filter(|r| [90, 180, 270, -90].contains(r));
        let turn = turn.ok_or_else(|| Fault::invalid("'rotate' must be 90, 180 or 270"))?;
        operations.extend(["-rotate".into(), turn.to_string()]);
    }
    if args["strip_metadata"] == true {
        operations.push("-strip".into());
    }
    if operations.is_empty() {
        return Err(Fault::invalid(
            "give at least one of resize, rotate, strip_metadata",
        ));
    }
    let mut made = vec![];
    for source in sources {
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let suffix = source
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let target = source.with_file_name(format!("{stem}-edited{suffix}"));
        paths::checked(&target, false)?;
        new_output(&target)?;
        let mut command = vec![text(&source)];
        command.extend(operations.iter().cloned());
        produce(&target, "magick", command, 120).await?;
        created("edit_images", &target, "")?;
        made.push(text(&target));
    }
    Ok(format!(
        "Edited copies (the originals are untouched):\n{}",
        made.join("\n")
    ))
}
async fn pdf(ws: &str, args: &Value) -> Result<String> {
    let output = paths::path(ws, required(args, "output")?)?;
    new_output(&output)?;
    match args["action"].as_str() {
        Some("merge") => {
            let mut sources = vec![];
            for item in args["paths"].as_array().into_iter().flatten() {
                sources.push(text(&existing(ws, item.as_str().unwrap_or(""))?));
            }
            if sources.len() < 2 {
                return Err(Fault::invalid(
                    "'paths' must list at least two PDFs to merge",
                ));
            }
            let count = sources.len();
            produce(&output, "pdfunite", sources, 300).await?;
            created("pdf_pages", &output, &format!("Merged {count} PDFs into"))
        }
        Some("extract") => {
            let source = existing(ws, required(args, "path")?)?;
            let spec = args["pages"].as_str().unwrap_or("");
            let wanted = pages(spec)?;
            let scratch = tempfile::tempdir()
                .map_err(|e| Fault::failed(format!("could not prepare the pages: {e}")))?;
            let mut parts: Vec<PathBuf> = vec![];
            for page in wanted {
                let part = scratch.path().join(format!("{page:05}.pdf"));
                let n = page.to_string();
                gate::checked(
                    "pdfseparate",
                    &["-f", &n, "-l", &n, &text(&source), &text(&part)],
                    120,
                )
                .await?;
                parts.push(part);
            }
            if let [single] = parts.as_slice() {
                let (single, target) = (single.clone(), output.clone());
                gate::commit(move || {
                    super::outputs::staged(&target, |pending| {
                        fs::copy(&single, pending)
                            .map(|_| ())
                            .map_err(|e| Fault::failed(e.to_string()))
                    })
                })
                .await?;
            } else {
                produce(
                    &output,
                    "pdfunite",
                    parts.iter().map(|p| text(p)).collect(),
                    300,
                )
                .await?;
            }
            created(
                "pdf_pages",
                &output,
                &format!("Saved pages {spec} of {} as", name(&source)),
            )
        }
        _ => Err(Fault::invalid("'action' must be merge or extract")),
    }
}
pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<String> {
    match name {
        "convert_file" => convert(ws, args).await,
        "edit_images" => edit_images(ws, args).await,
        "pdf_pages" => pdf(ws, args).await,
        _ => {
            let source = existing(ws, required(args, "path")?)?;
            let language = args["language"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("eng");
            if !language.replace('+', "").chars().all(char::is_alphabetic) || language == "+" {
                return Err(Fault::invalid(
                    "'language' must be a tesseract language code such as eng or deu",
                ));
            }
            let found = gate::checked(
                "tesseract",
                &[text(&source).as_str(), "-", "-l", language],
                120,
            )
            .await?;
            Ok(gate::shorten(if found.is_empty() {
                "No text was found in the picture.".into()
            } else {
                found
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_lists_follow_the_reference_form() {
        assert_eq!(pages("1-3, 5").unwrap(), vec![1, 2, 3, 5]);
        assert!(pages("a-b").is_err());
        assert!(pages("1-999999").is_err());
    }
}
