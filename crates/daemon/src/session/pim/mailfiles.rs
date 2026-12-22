//! The readable text of a received mail's files for `read_mail` (the
//! attachment-reading half of the reference `mail_client.py`:
//! `_attachment_excerpt`, `_reading_hint`, `_attachment_label`).
//!
//! A file part's type comes from its name's extension, else from its MIME
//! type (`EXTENSIONS`, as Python's `mimetypes.guess_extension` maps them).
//! Plain text and Markdown are decoded from the part's bytes as UTF-8 with
//! replacement (text with a NUL byte gives nothing); PDF, Word and
//! OpenDocument text go through the meaning index's bounded readers
//! (`meaning::text::extract`: `pdftotext`, a bounded zip and XML read, and
//! with OCR the pictures pasted in and scanned PDF pages); pictures are read
//! with Tesseract (`meaning::text::recognize`) only when OCR is asked, and
//! kept only when they contain a few real words (`useful`). Nothing is
//! written to disk: the bytes come from the fetched message, so no local
//! path or private folder is involved. Files over `mail::MAX_ATTACHMENT_BYTES`
//! are not read. Any reader failure, a missing program included, gives no
//! text, which the status reports.
//!
//! `excerpt` returns the inventory status ("unsupported file type", "not
//! previewed", "no readable file data", "larger than the attachment reading
//! limit", "no text extracted", "no readable text" or "text extracted") and
//! the quoted excerpt, with the reference's note when the excerpt holds
//! label/value lines and a pointer to the next offset when more text follows.
use super::{super::meaning, mail::MAX_ATTACHMENT_BYTES, mime::Part};
use regex::Regex;
use std::{path::Path, sync::LazyLock};

const TEXT_TYPES: [&str; 4] = ["txt", "md", "markdown", "rst"];
const IMAGE_TYPES: [&str; 7] = ["png", "jpg", "jpeg", "tif", "tiff", "webp", "bmp"];
/// MIME types of readable files and their extensions.
const EXTENSIONS: [(&str, &str); 11] = [
    ("text/plain", "txt"),
    ("text/markdown", "md"),
    ("text/x-rst", "rst"),
    ("application/pdf", "pdf"),
    (
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "docx",
    ),
    ("application/vnd.oasis.opendocument.text", "odt"),
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/tiff", "tiff"),
    ("image/webp", "webp"),
    ("image/bmp", "bmp"),
];
/// At least two explicit "Label: value" lines in a row, as on forms and
/// invoices.
static LABELED_LINES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(?:[ \t]*[^\W\d_][\w '/().’–-]{0,60}:[ \t]+\S[^\n]*(?:\n|\z)){2,}").unwrap()
});
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\W\d_]{3,}").unwrap());

fn supported(ext: &str) -> bool {
    TEXT_TYPES.contains(&ext) || IMAGE_TYPES.contains(&ext) || matches!(ext, "pdf" | "docx" | "odt")
}
/// The file's readable type, without the dot; none when unsupported.
fn file_type(part: &Part) -> Option<String> {
    let name = part.filename().unwrap_or_default();
    let ext = Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if supported(&ext) {
        return Some(ext);
    }
    EXTENSIONS
        .iter()
        .find(|(kind, _)| part.kind.eq_ignore_ascii_case(kind))
        .map(|(_, ext)| (*ext).to_owned())
}
/// The label a file has in the inventory and in excerpts.
pub(super) fn label(part: &Part, index: usize) -> String {
    let name = part.filename().unwrap_or_else(|| "unnamed file".into());
    let name: String = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect();
    format!("Attachment {index}: {name}")
}
/// OCR text with at least three real words, else "".
fn useful(text: &str) -> String {
    if WORD.find_iter(text).count() >= 3 {
        text.trim().to_owned()
    } else {
        String::new()
    }
}
/// A PDF's text layer as the reference joins it: pages without the form
/// feeds, blank pages dropped, a blank line between pages.
fn pages(text: &str) -> String {
    text.split('\x0c')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}
/// The text of `data` of type `ext`, at most `max_chars` characters; "" when
/// nothing can be read.
async fn extract(data: &[u8], ext: &str, ocr: bool, max_chars: usize) -> String {
    let text = if TEXT_TYPES.contains(&ext) {
        let head = &data[..data.len().min(max_chars.saturating_mul(4))];
        if head.contains(&0) {
            return String::new();
        }
        String::from_utf8_lossy(head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head)).into_owned()
    } else if IMAGE_TYPES.contains(&ext) {
        if !ocr {
            return String::new();
        }
        useful(&meaning::text::recognize(data).await.unwrap_or_default())
    } else {
        // The PDF reader refuses output past four bytes a character of its
        // limit, so a long document gets room for all its text layer.
        let room = if ext == "pdf" {
            max_chars.max(MAX_ATTACHMENT_BYTES as usize / 4)
        } else {
            max_chars
        };
        let name = format!("attachment.{ext}");
        let text = meaning::text::extract(Path::new(&name), data, ocr, room)
            .await
            .unwrap_or_default();
        if ext == "pdf" && !ocr {
            pages(&text)
        } else {
            text
        }
    };
    text.trim().chars().take(max_chars).collect()
}
/// What the inventory says after the status.
pub(super) fn hint(status: &str, index: usize) -> String {
    match status {
        "not previewed" => format!("{status}, Happy Bot can read attachment {index}"),
        "no text extracted" => format!("{status}, Happy Bot can try OCR on attachment {index}"),
        _ => status.to_owned(),
    }
}
/// The reading status for the inventory, and any text actually obtained:
/// `length` characters from `offset`, quoted under the file's label.
pub(super) async fn excerpt(
    part: &Part,
    index: usize,
    offset: usize,
    length: usize,
    ocr: bool,
    open_file: bool,
) -> (&'static str, String) {
    let Some(ext) = file_type(part) else {
        return ("unsupported file type", String::new());
    };
    if !open_file {
        return ("not previewed", String::new());
    }
    let data = &part.body;
    if data.is_empty() {
        return ("no readable file data", String::new());
    }
    if data.len() as u64 > MAX_ATTACHMENT_BYTES {
        return ("larger than the attachment reading limit", String::new());
    }
    let text: Vec<char> = extract(data, &ext, ocr, offset + length + 1)
        .await
        .chars()
        .collect();
    if text.is_empty() {
        let status = if !ocr && !TEXT_TYPES.contains(&ext.as_str()) {
            "no text extracted"
        } else {
            "no readable text"
        };
        return (status, String::new());
    }
    let start = offset.min(text.len());
    let end = (offset + length).min(text.len());
    let excerpt: String = text[start..end].iter().collect();
    let layout = if LABELED_LINES.is_match(&excerpt) {
        "Document fields in this excerpt use the sender's labels. Each value applies to its own field.\n\n"
    } else {
        ""
    };
    let more = if text.len() > offset + length {
        format!(
            "\nHappy Bot can continue with attachment {index}, offset {}.",
            offset + length
        )
    } else {
        String::new()
    };
    let shown = if excerpt.is_empty() {
        "(end of attachment)"
    } else {
        &excerpt
    };
    (
        "text extracted",
        format!("{layout}{}\n{shown}{more}", label(part, index)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn file(kind: &str, name: &str, body: &[u8]) -> Part {
        let disposition = if name.is_empty() {
            String::new()
        } else {
            format!("Content-Disposition: attachment; filename=\"{name}\"\r\n")
        };
        let mut raw = format!("Content-Type: {kind}\r\n{disposition}\r\n").into_bytes();
        raw.extend_from_slice(body);
        Part::parse(&raw)
    }
    fn docx(text: &str) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        out.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        write!(out, "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:body></w:document>").unwrap();
        out.finish().unwrap().into_inner()
    }

    #[tokio::test]
    async fn statuses_and_excerpts_follow_the_reference() {
        let notes = file("text/plain", "notes.txt", b"Platform 4");
        assert_eq!(
            excerpt(&notes, 1, 0, 2400, false, true).await,
            (
                "text extracted",
                "Attachment 1: notes.txt\nPlatform 4".into()
            )
        );
        assert_eq!(
            excerpt(&notes, 1, 0, 2400, false, false).await.0,
            "not previewed"
        );
        assert_eq!(
            hint("not previewed", 2),
            "not previewed, Happy Bot can read attachment 2"
        );
        let page = file("text/html", "page.html", b"<p>x</p>");
        assert_eq!(
            excerpt(&page, 1, 0, 2400, false, true).await.0,
            "unsupported file type"
        );
        // The MIME type names the type when the name does not.
        let word = file(
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "letter",
            &docx("Dear Ana"),
        );
        assert_eq!(
            excerpt(&word, 3, 0, 2400, false, true).await.1,
            "Attachment 3: letter\nDear Ana"
        );
        let picture = file("image/png", "scan.png", b"\x89PNG\r\n\x1a\n");
        assert_eq!(
            excerpt(&picture, 1, 0, 2400, false, true).await.0,
            "no text extracted"
        );
        assert_eq!(
            hint("no text extracted", 1),
            "no text extracted, Happy Bot can try OCR on attachment 1"
        );
        let empty = file("text/plain", "e.txt", b"");
        assert_eq!(
            excerpt(&empty, 1, 0, 2400, false, true).await.0,
            "no readable file data"
        );
        let binary = file("text/plain", "b.txt", b"a\0b");
        assert_eq!(
            excerpt(&binary, 1, 0, 2400, true, true).await.0,
            "no readable text"
        );
    }

    #[tokio::test]
    async fn long_text_continues_and_forms_are_marked() {
        let long = file("text/plain", "long.md", "é".repeat(10).as_bytes());
        let (_, first) = excerpt(&long, 2, 0, 4, true, true).await;
        assert_eq!(
            first,
            "Attachment 2: long.md\néééé\nHappy Bot can continue with attachment 2, offset 4."
        );
        let (_, last) = excerpt(&long, 2, 8, 4, true, true).await;
        assert_eq!(last, "Attachment 2: long.md\néé");
        let (_, past) = excerpt(&long, 2, 50, 4, true, true).await;
        assert_eq!(past, "Attachment 2: long.md\n(end of attachment)");
        let form = file(
            "text/plain",
            "form.txt",
            b"Name: Ana\nDate of birth: 1990\n",
        );
        assert!(
            excerpt(&form, 1, 0, 2400, false, true)
                .await
                .1
                .starts_with("Document fields in this excerpt use the sender's labels.")
        );
        assert_eq!(pages("one\x0c\x0c two \x0c"), "one\n\ntwo");
        assert_eq!(useful("a b c"), "");
        assert_eq!(useful(" Total due today "), "Total due today");
    }
}
