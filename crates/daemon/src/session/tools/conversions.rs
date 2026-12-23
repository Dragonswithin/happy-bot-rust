//! Conversions that make new files from pictures, sound, video and PDFs, and text from pictures.
//!
//! Port of `convert_file`, `edit_images`, `pdf_pages` and `text_from_image`
//! from Happy Bot KDE `tools/documents.py`. This file holds the rules, which are
//! the same everywhere: inputs are never changed and no existing file is
//! replaced. The result is made in a private staging folder beside the target
//! (`Staged`), published under a name that must still be free
//! (`transfer::publish_new`), and then journalled as `output_created` so undo
//! moves it to the trash. `system` does the work: `programs` with the programs of
//! Linux, `windows` with the parts of Windows. They say which formats they write.
//!
//! The work is awaited with the reference's timeouts (2 to 30 minutes) and ended
//! with everything it started on timeout or cancellation.
use super::{
    Fault, Result, Value, gate,
    outputs::{created, existing, new_output},
    paths, required, transfer,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(target_os = "linux")]
#[path = "conversions/programs.rs"]
mod system;
#[cfg(windows)]
#[path = "conversions/windows.rs"]
mod system;
use system::{AUDIO_VIDEO, IMAGES};

pub(super) const NAMES: &[&str] = &[
    "convert_file",
    "edit_images",
    "pdf_pages",
    "text_from_image",
];
const MAX_PAGES: usize = 2000;

/// The wanted changes to a picture, already checked.
struct Change {
    /// `50%`, `1920x` or `800x600`.
    resize: Option<String>,
    /// Degrees to the right: 90, 180, 270 or -90.
    rotate: Option<i64>,
    /// Remove the metadata.
    strip: bool,
}
/// A PDF file and the pages wanted from it, counted from 1. All if missing.
type Part = (PathBuf, Option<Vec<usize>>);

/// Where a result is made before it gets its name. The folder goes away with this.
struct Staged {
    room: PathBuf,
    pending: PathBuf,
}
impl Staged {
    async fn beside(target: &Path) -> Result<Self> {
        let parent = target.parent().unwrap_or(Path::new("/")).to_path_buf();
        let room = gate::work(move || {
            transfer::staging(&parent, ".happy-bot-output-")
                .map_err(|e| Fault::failed(format!("could not prepare the output: {e}")))
        })
        .await?;
        let pending = room.join(target.file_name().unwrap_or_default());
        Ok(Self { room, pending })
    }
    fn publish(self, target: &Path) -> Result<()> {
        transfer::publish_new(&self.pending, target)
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.room);
    }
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
    let staged = Staged::beside(&target).await?;
    system::convert(&source, to, &staged.pending).await?;
    staged.publish(&target)?;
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
    let resize = match &args["resize"] {
        Value::Null => None,
        size => {
            let size = size.as_str().unwrap_or("");
            let digits = size.replace(['%', 'x'], "");
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Fault::invalid(
                    "'resize' must look like 50% or 1920x or 800x600",
                ));
            }
            Some(size.to_owned())
        }
    };
    let rotate = match &args["rotate"] {
        Value::Null => None,
        turn => Some(
            turn.as_i64()
                .filter(|r| [90, 180, 270, -90].contains(r))
                .ok_or_else(|| Fault::invalid("'rotate' must be 90, 180 or 270"))?,
        ),
    };
    let strip = args["strip_metadata"] == true;
    if resize.is_none() && rotate.is_none() && !strip {
        return Err(Fault::invalid(
            "give at least one of resize, rotate, strip_metadata",
        ));
    }
    let change = Change {
        resize,
        rotate,
        strip,
    };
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
        let staged = Staged::beside(&target).await?;
        system::edit(&source, &change, &staged.pending).await?;
        staged.publish(&target)?;
        created("edit_images", &target, "")?;
        made.push(target.to_string_lossy().into_owned());
    }
    Ok(format!(
        "Edited copies (the originals are untouched):\n{}",
        made.join("\n")
    ))
}
async fn pdf(ws: &str, args: &Value) -> Result<String> {
    let output = paths::path(ws, required(args, "output")?)?;
    new_output(&output)?;
    let (parts, what): (Vec<Part>, _) = match args["action"].as_str() {
        Some("merge") => {
            let mut sources = vec![];
            for item in args["paths"].as_array().into_iter().flatten() {
                sources.push((existing(ws, item.as_str().unwrap_or(""))?, None));
            }
            if sources.len() < 2 {
                return Err(Fault::invalid(
                    "'paths' must list at least two PDFs to merge",
                ));
            }
            let what = format!("Merged {} PDFs into", sources.len());
            (sources, what)
        }
        Some("extract") => {
            let source = existing(ws, required(args, "path")?)?;
            let spec = args["pages"].as_str().unwrap_or("");
            let what = format!("Saved pages {spec} of {} as", name(&source));
            (vec![(source, Some(pages(spec)?))], what)
        }
        _ => return Err(Fault::invalid("'action' must be merge or extract")),
    };
    let staged = Staged::beside(&output).await?;
    system::join(parts, &staged.pending).await?;
    staged.publish(&output)?;
    created("pdf_pages", &output, &what)
}
pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<String> {
    match name {
        "convert_file" => convert(ws, args).await,
        "edit_images" => edit_images(ws, args).await,
        "pdf_pages" => pdf(ws, args).await,
        _ => {
            let source = existing(ws, required(args, "path")?)?;
            let language = args["language"].as_str().filter(|s| !s.is_empty());
            let found = system::read(&source, language).await?;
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
