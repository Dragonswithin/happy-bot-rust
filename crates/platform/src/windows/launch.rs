//! Start programs and open files the way Windows does.
//!
//! `linux/launch.rs` offers the same functions to the shared `files` module.
//! Nothing here starts a program: callers get a command to run after their
//! own checks. Opening files is not written yet and says so.
use happy_bot_core::search::{Backend, Outcome, Problem};
use std::{
    env,
    fs::Metadata,
    path::{Path, PathBuf},
    process::Command,
};
use windows::{Win32::UI::Shell::AssocIsDangerous, core::HSTRING};

/// An installed program on `PATH`. Only `.exe` files count: a batch file would
/// be run by the command shell, which reads its arguments as code.
pub fn program(name: &str) -> Option<PathBuf> {
    let file = if name.to_ascii_lowercase().ends_with(".exe") {
        name.to_owned()
    } else {
        format!("{name}.exe")
    };
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&file))
        .find(|file| file.is_file())
}
/// Devices have names of their own on Windows, which are never local paths.
pub fn system_view(_: &Path) -> bool {
    false
}
/// Whether opening this file would run it instead of showing it, or whether
/// its name hides what it is. Windows decides by the extension.
pub fn runs_code(path: &Path, _: &Metadata) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return true;
    };
    // These characters turn the shown order around, so "exe" can look like "fdp".
    if name
        .chars()
        .any(|c| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
    {
        return true;
    }
    let Some(extension) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let extension = extension.to_ascii_lowercase();
    // SAFETY: the string ends with a zero and outlives the call.
    CODE.contains(&extension.as_str())
        || unsafe { AssocIsDangerous(&HSTRING::from(format!(".{extension}"))) }.as_bool()
}
/// Files that start something, besides those Windows itself calls dangerous.
const CODE: &[&str] = &[
    "appinstaller",
    "application",
    "appref-ms",
    "appx",
    "appxbundle",
    "bat",
    "chm",
    "cmd",
    "com",
    "cpl",
    "diagcab",
    "dll",
    "exe",
    "gadget",
    "hta",
    "inf",
    "iqy",
    "iso",
    "jar",
    "js",
    "jse",
    "lnk",
    "msc",
    "msi",
    "msix",
    "msixbundle",
    "msp",
    "mst",
    "pif",
    "ps1",
    "psd1",
    "psm1",
    "py",
    "pyc",
    "pyw",
    "pyz",
    "rdp",
    "reg",
    "scf",
    "scr",
    "sct",
    "search-ms",
    "settingcontent-ms",
    "slk",
    "theme",
    "themepack",
    "url",
    "vb",
    "vbe",
    "vbs",
    "vhd",
    "vhdx",
    "website",
    "ws",
    "wsc",
    "wsf",
    "wsh",
    "xll",
];

pub fn desktop_opener(_: &str) -> Outcome<Command> {
    Err(Problem::new(
        "unavailable",
        "Opening files is not available on Windows yet.",
    ))
}
pub fn index_command(_: Backend, _: &str, _: usize) -> Outcome<Command> {
    Err(Problem::invalid("Unsupported file index."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_and_disguises_are_not_documents() {
        let dir = tempfile::tempdir().unwrap();
        let meta = dir.path().metadata().unwrap();
        let runs = |name: &str| runs_code(&dir.path().join(name), &meta);
        for name in [
            "a.pdf",
            "Café tax.docx",
            "notes.txt",
            "photo.jpeg",
            "README",
        ] {
            assert!(!runs(name), "{name}");
        }
        for name in [
            "a.exe",
            "invoice.pdf.exe",
            "a.LNK",
            "a.ps1",
            "a.url",
            "a.msi",
            "a.js",
            "annual\u{202E}fdp.docx",
        ] {
            assert!(runs(name), "{name}");
        }
    }

    #[test]
    fn programs_are_found_by_name() {
        assert!(program("cmd").is_some_and(|p| p.is_absolute()));
        assert_eq!(program("cmd"), program("cmd.exe"));
        assert!(program("happy-bot-missing").is_none());
    }
}
