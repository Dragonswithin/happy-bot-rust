//! The programs that read PDF files and pictures on Linux: Poppler's `pdftotext`
//! and `pdftoppm`, and Tesseract.
//!
//! They get the bytes on their input, never a path, and `process::run` bounds
//! their output and time and ends them with everything they started. A missing
//! program is an error that names it. `windows.rs` offers the same functions.
use super::unreadable;
use crate::session::{api::Result, process};

/// What `cmd` makes of `bytes`, or nothing if it refuses them.
async fn read(
    cmd: &str,
    args: &[&str],
    bytes: &[u8],
    max: usize,
    seconds: u64,
) -> Result<Option<Vec<u8>>> {
    let mut command = process::command(cmd)?;
    command
        .args(args)
        .env("OMP_THREAD_LIMIT", "1")
        .env("LC_ALL", "C");
    let out = process::run(&mut command, bytes, max, seconds).await?;
    Ok(out.success.then_some(out.stdout))
}
/// The text a PDF file contains, at most `max` bytes, with a form feed after each
/// page. Nothing if the file cannot be read.
pub(in crate::session) async fn pdf_text(
    pdf: &[u8],
    max: usize,
    seconds: u64,
) -> Result<Option<Vec<u8>>> {
    read("pdftotext", &["-enc", "UTF-8", "-", "-"], pdf, max, seconds).await
}
/// The writing on a picture.
pub(in crate::session) async fn recognize(bytes: &[u8]) -> Result<String> {
    let text = read(
        "tesseract",
        &["stdin", "stdout", "-l", "eng"],
        bytes,
        8 * 1024 * 1024,
        180,
    )
    .await?
    .ok_or_else(unreadable)?;
    Ok(String::from_utf8_lossy(&text).trim().into())
}
/// The writing on a picture of page `number`, counted from 1.
pub(super) async fn scan(pdf: &[u8], number: usize) -> Result<String> {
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
    .await?
    .ok_or_else(unreadable)?;
    recognize(&picture).await
}
