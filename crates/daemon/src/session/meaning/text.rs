//! Extract selected documents from verified bytes, never from an untrusted
//! archive path. Bound decompression and feed external readers via stdin.
//!
//! An empty text means that nothing was found within those bounds. If a page
//! or picture could not be read and nothing else was found, that is an error
//! instead: the index does not read a file without text again (`database.rs`),
//! so a missing program must not make a scan look empty.
use crate::session::{
    api::{Fault, Result},
    process,
};
use std::{
    io::{Cursor, Read},
    path::Path,
    sync::LazyLock,
};

fn unreadable() -> Fault {
    Fault::failed("Could not read this document.")
}
fn image(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "bmp" | "tif" | "tiff" | "webp"
    )
}
/// Separate programs read PDF files and pictures. Windows has none of them yet.
pub fn supported(path: &Path, ocr: bool) -> bool {
    let ext = extension(path);
    matches!(
        ext.as_str(),
        "txt" | "md" | "markdown" | "rst" | "odt" | "docx"
    ) || cfg!(target_os = "linux") && (ext == "pdf" || ocr && image(&ext))
}
fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}
fn office(bytes: &[u8], docx: bool, ocr: bool) -> Result<(String, Vec<Vec<u8>>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| unreadable())?;
    if archive.len() > 20000 {
        return Err(unreadable());
    }
    let mut xml = String::new();
    {
        let file = archive
            .by_name(if docx {
                "word/document.xml"
            } else {
                "content.xml"
            })
            .map_err(|_| unreadable())?;
        if file.size() > 100 * 1024 * 1024 {
            return Err(unreadable());
        }
        file.take(100 * 1024 * 1024 + 1)
            .read_to_string(&mut xml)
            .map_err(|_| unreadable())?;
    }
    let doc = roxmltree::Document::parse_with_options(
        &xml,
        roxmltree::ParsingOptions {
            nodes_limit: 2_000_000,
            ..Default::default()
        },
    )
    .map_err(|_| unreadable())?;
    let mut text = String::new();
    for p in doc
        .descendants()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "p" | "h"))
    {
        for node in p.descendants() {
            if node.is_text()
                && (!docx
                    || node
                        .parent_element()
                        .is_some_and(|e| e.tag_name().name() == "t"))
            {
                text.push_str(node.text().unwrap_or_default())
            } else if node.is_element()
                && matches!(node.tag_name().name(), "s" | "tab" | "br" | "line-break")
            {
                text.push(' ')
            }
        }
        text.push('\n');
    }
    let mut pics = vec![];
    let mut budget = 50 * 1024 * 1024;
    if ocr {
        for idx in 0..archive.len() {
            let Ok(mut file) = archive.by_index(idx) else {
                continue;
            };
            if file.size() > budget
                || file.is_dir()
                || !file
                    .name()
                    .starts_with(if docx { "word/media/" } else { "Pictures/" })
                || !image(&extension(Path::new(file.name())))
            {
                continue;
            }
            let mut data = vec![];
            if file
                .by_ref()
                .take(budget + 1)
                .read_to_end(&mut data)
                .is_ok()
                && data.len() as u64 <= budget
            {
                budget -= data.len() as u64;
                pics.push(data);
            }
            if pics.len() == 30 {
                break;
            }
        }
    }
    Ok((text, pics))
}
async fn read(cmd: &str, args: &[&str], bytes: &[u8], max: usize, seconds: u64) -> Result<Vec<u8>> {
    let mut command = process::command(cmd)?;
    command
        .args(args)
        .env("OMP_THREAD_LIMIT", "1")
        .env("LC_ALL", "C");
    let out = process::run(&mut command, bytes, max, seconds).await?;
    if !out.success {
        return Err(unreadable());
    }
    Ok(out.stdout)
}
pub(in crate::session) async fn recognize(bytes: &[u8]) -> Result<String> {
    let text = read(
        "tesseract",
        &["stdin", "stdout", "-l", "eng"],
        bytes,
        8 * 1024 * 1024,
        180,
    )
    .await?;
    Ok(String::from_utf8_lossy(&text).trim().into())
}
/// `text`, unless it is empty because the part behind `failed` is missing.
fn complete(text: String, failed: Option<Fault>) -> Result<String> {
    match failed {
        Some(e) if text.trim().is_empty() => Err(e),
        _ => Ok(text),
    }
}
/// The text on a picture of page `number`, counted from 1.
async fn scan(pdf: &[u8], number: usize) -> Result<String> {
    let n = number.to_string();
    let picture = read(
        "pdftoppm",
        &[
            "-f",
            &n,
            "-l",
            &n,
            "-singlefile",
            "-r",
            "200",
            "-scale-to",
            "3200",
            "-png",
            "-",
        ],
        pdf,
        50 * 1024 * 1024,
        60,
    )
    .await?;
    recognize(&picture).await
}
async fn pdf(bytes: &[u8], ocr: bool, limit: usize) -> Result<String> {
    let data = read(
        "pdftotext",
        &["-enc", "UTF-8", "-", "-"],
        bytes,
        (limit * 4).max(1024 * 1024),
        300,
    )
    .await?;
    let decoded = String::from_utf8_lossy(&data);
    if !ocr {
        return Ok(decoded.into_owned());
    }
    let mut text = String::new();
    let mut pages = decoded.split('\x0c').peekable();
    let mut scanned = 0;
    let mut page = 0;
    let mut failed = None;
    while let Some(line) = pages.next() {
        page += 1;
        if line.is_empty() && pages.peek().is_none() {
            break;
        }
        text.push_str(line.trim());
        text.push('\n');
        if line.trim().chars().count() < 20 && scanned < 200 {
            scanned += 1;
            match scan(bytes, page).await {
                Ok(extra) => {
                    text.push_str(&extra);
                    text.push('\n');
                }
                Err(e) => failed = Some(e),
            }
        }
        if text.len() > limit * 4 {
            break;
        }
    }
    complete(text, failed)
}
pub(in crate::session) async fn extract(
    path: &Path,
    bytes: &[u8],
    ocr: bool,
    limit: usize,
) -> Result<String> {
    let ext = extension(path);
    let text = match ext.as_str() {
        "pdf" => pdf(bytes, ocr, limit).await?,
        "docx" | "odt" => {
            let (mut text, images) = office(bytes, ext == "docx", ocr)?;
            let mut failed = None;
            for image in images {
                match recognize(&image).await {
                    Ok(extra) => {
                        text.push('\n');
                        text.push_str(&extra);
                    }
                    Err(e) => failed = Some(e),
                }
            }
            complete(text, failed)?
        }
        e if image(e) && ocr => recognize(bytes).await?,
        _ => std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .ok()
            .filter(|t| !t.contains('\0'))
            .ok_or_else(unreadable)?
            .to_owned(),
    };
    Ok(text.trim().chars().take(limit).collect())
}
pub(super) fn passages(title: &str, body: &str) -> Vec<String> {
    static SPACES: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new("[ \t]+").unwrap());
    static BREAKS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\n\s*\n+").unwrap());
    let normalized = SPACES.replace_all(body, " ");
    let chars = BREAKS
        .replace_all(&normalized, "\n\n")
        .trim()
        .chars()
        .collect::<Vec<_>>();
    let mut rows = vec![];
    let mut start = 0;
    while start < chars.len() {
        let mut end = (start + 1000).min(chars.len());
        if end < chars.len()
            && let Some(pos) = (start + 500..end).rev().find(|&i| {
                chars[i] == '\n' || chars[i] == '.' && i + 1 < end && chars[i + 1] == ' '
            })
        {
            end = pos + 1;
        }
        let piece = chars[start..end].iter().collect::<String>();
        if !piece.trim().is_empty() {
            rows.push(format!("{title}\n{}", piece.trim()))
        }
        if end == chars.len() {
            break;
        }
        start = end - 150;
    }
    rows
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlapping_passages_use_characters() {
        let rows = passages(
            "Café",
            &format!("{}.  Paris\n\n  \n{}", "é".repeat(720), "tea".repeat(180)),
        );
        assert_eq!(rows.len(), 2);
        assert!(rows[0].starts_with("Café\né"));
        assert!(rows[1].contains("Paris\n\ntea"));
    }
    #[test]
    fn a_page_that_could_not_be_read_is_not_an_empty_one() {
        let read = |text: &str, failed| complete(text.into(), failed).ok();
        assert_eq!(read("\n \n", Some(unreadable())), None);
        assert_eq!(read("\n \n", None).as_deref(), Some("\n \n"));
        assert_eq!(read("One\n", Some(unreadable())).as_deref(), Some("One\n"));
    }
}
