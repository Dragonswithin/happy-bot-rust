//! Attachment bytes live only for a single turn and must match the preview.
//! `Files` also carries the turn's Help screenshot, kept apart from user
//! attachments so it never forces a vision-only model chain.
use super::{
    Session,
    api::{self, Fault, Result},
    platform, process, search, store,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

fn failure(text: &str) -> Fault {
    Fault::new("attachment", text)
}
pub(super) fn checked_path(raw: &str) -> Result<PathBuf> {
    let src = Path::new(raw);
    if !src.is_absolute() || raw.chars().any(char::is_control) {
        return Err(failure("Choose a local file or folder."));
    }
    let file = src
        .canonicalize()
        .map_err(|_| failure("The selected path is no longer accessible."))?;
    if platform::files::private_roots()
        .into_iter()
        .any(|root| file.starts_with(&root) || src.starts_with(&root))
        || ["/proc", "/sys", "/dev"]
            .iter()
            .any(|root| file.starts_with(root))
        || file.metadata().is_ok_and(|m| m.is_file() && m.nlink() != 1)
    {
        return Err(Fault::denied("That path contains private or special data."));
    }
    Ok(file)
}
pub(super) fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}
pub(super) fn data_url(mime: &str, data: &[u8]) -> String {
    format!("data:{mime};base64,{}", STANDARD.encode(data))
}
#[derive(Default)]
pub(super) struct Files {
    pub previews: Vec<Value>,
    pub docs: Vec<Value>,
    pub images: Vec<String>,
    /// The Help screenshot chosen for this turn; shown only to a model with
    /// vision that the app context policy allows (`context::prepare`).
    pub help_image: Option<String>,
}
impl Files {
    pub fn matches(&self, digests: &Value) -> bool {
        self.previews.is_empty()
            || digests.as_array().is_some_and(|list| {
                list.len() == self.previews.len()
                    && list
                        .iter()
                        .zip(&self.previews)
                        .all(|(a, b)| a == &b["digest"])
            })
    }
}
pub(super) async fn load(s: &Session, paths: &Value) -> Result<Files> {
    let mut files = Files::default();
    let list = paths
        .as_array()
        .filter(|l| l.len() <= 8)
        .ok_or_else(|| failure("Choose up to eight attachments."))?;
    let mut size = 0;
    for item in list {
        let path = item
            .as_str()
            .ok_or_else(|| failure("Choose a local file."))?
            .to_owned();
        let raw = path.clone();
        let mut bytes = api::blocking(move || {
            let path = checked_path(&raw)?;
            happy_bot_core::read_regular(&path, 8 * 1024 * 1024)
                .map_err(|_| failure("Choose a readable file no larger than 8 MiB."))
        })
        .await?;
        let name = Path::new(&path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let digest = store::hash(&bytes);
        if let Some(mime) = image_type(&bytes) {
            files
                .previews
                .push(json!({"name":name,"kind":"image","digest":digest,"preview":""}));
            files
                .docs
                .push(json!({"attached_picture":name,"path":path}));
            files.images.push(data_url(mime, &bytes));
            continue;
        }
        let mut kind = "text";
        let ext = Path::new(name)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "docx" | "odt") {
            let body =
                super::meaning::text::extract(Path::new(name), &bytes, false, 100_001).await?;
            kind = if ext == "docx" { "DOCX" } else { "ODT" };
            bytes = body.into_bytes();
        } else if ext == "pdf" || bytes.starts_with(b"%PDF-") {
            let out = process::run(
                process::command("pdftotext")?.args(["-enc", "UTF-8", "-", "-"]),
                &bytes,
                400_000,
                15,
            )
            .await?;
            if !out.success {
                return Err(failure("The PDF could not be read. Try a shorter excerpt."));
            }
            bytes = out.stdout;
            kind = "PDF";
        }
        let content = std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
            .ok()
            .filter(|s| !s.contains('\0') && !s.trim().is_empty())
            .ok_or_else(|| failure("Choose UTF-8 text, PDF, DOCX, ODT, PNG, JPEG or WebP."))?;
        size += content.chars().count();
        if size > 100_000 {
            return Err(failure("The selected documents exceed 100,000 characters."));
        }
        if search::private(content, &s.settings().value, &s.token, false) {
            return Err(failure("An attachment contains private Happy Bot data."));
        }
        files.previews.push(json!({"name":name,"kind":kind,"digest":digest,"preview":content.chars().take(240).collect::<String>()}));
        files
            .docs
            .push(json!({"attached_document":name,"contents":content}));
    }
    Ok(files)
}
