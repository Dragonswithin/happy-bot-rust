//! Start programs and open files the way Windows does.
//!
//! `linux/launch.rs` offers the same functions to the shared `files` module.
//! Callers get a `Launch` to start after their own checks. It goes to the
//! Windows shell, which opens a document, folder, web address, application or
//! settings page with the program the user chose for it. No command line is
//! built. The index of Windows Search is asked inside this process (`index`).
use super::{com, index};
use crate::home;
use happy_bot_core::search::{Backend, Outcome, Problem};
use std::{
    env,
    fs::Metadata,
    path::{Path, PathBuf},
    process::Command,
};
use windows::{
    Win32::{
        Foundation::ERROR_NO_ASSOCIATION,
        System::Com::CoTaskMemFree,
        UI::{
            Shell::{
                AssocIsDangerous, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
                SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

/// Something that was checked and can be started once.
#[derive(Debug)]
pub struct Launch {
    target: HSTRING,
    /// Show the item in its folder instead of opening it.
    select: bool,
}
impl Launch {
    pub(crate) fn open(target: &str) -> Self {
        Self {
            target: target.into(),
            select: false,
        }
    }
    /// Hand it to Windows. This blocks until Windows has found the program,
    /// and longer while Windows asks the user something.
    pub fn start(self) -> Result<()> {
        let _com = com::Apartment::enter();
        if self.select {
            return self.show();
        }
        let started = self.execute(PCWSTR::null());
        match started {
            // Let the user choose, as Explorer does for an unknown kind of file.
            Err(e) if e.code() == ERROR_NO_ASSOCIATION.to_hresult() => self.execute(w!("openas")),
            _ => started,
        }
    }
    fn execute(&self, verb: PCWSTR) -> Result<()> {
        // A program keeps its starting folder in use. It must not be ours,
        // which an update replaces.
        let folder = HSTRING::from(home().as_path());
        let mut request = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: verb,
            lpFile: PCWSTR(self.target.as_ptr()),
            lpDirectory: PCWSTR(folder.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: the structure states its size, and its strings outlive the call.
        unsafe { ShellExecuteExW(&mut request) }
    }
    fn show(&self) -> Result<()> {
        let mut item = std::ptr::null_mut();
        // SAFETY: Windows allocates the item, which is freed once.
        unsafe {
            SHParseDisplayName(&self.target, None, &mut item, 0, None)?;
            let shown = SHOpenFolderAndSelectItems(item, None, 0);
            CoTaskMemFree(Some(item.cast()));
            shown
        }
    }
}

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

/// Open a checked local path or web address.
pub fn desktop_opener(location: &str) -> Outcome<Launch> {
    let web = ["http://", "https://"].iter().any(|scheme| {
        location
            .get(..scheme.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(scheme))
    });
    // Windows puts an address between quotes on the browser's command line. No
    // path can hold a quote, and an address must not end them early.
    Ok(Launch::open(&if web {
        location.replace('"', "%22").replace('\\', "%5C")
    } else {
        location.to_owned()
    }))
}
/// Show a checked local path selected in its folder.
pub fn revealer(location: &str) -> Launch {
    Launch {
        target: location.into(),
        select: true,
    }
}

pub(crate) use index::{bases, find as system_index};
/// Whether this file index can be used here.
pub fn index_ready(backend: Backend) -> bool {
    match backend {
        Backend::Folders => true,
        Backend::Windows => index::ready(),
        _ => false,
    }
}
/// No index here is a program of its own.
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
    fn an_address_stays_one_argument() {
        let target = |location| String::from_utf16_lossy(&desktop_opener(location).unwrap().target);
        assert_eq!(
            target(r#"https://example.com/a" --flag\"#),
            "https://example.com/a%22 --flag%5C"
        );
        assert_eq!(target(r"C:\Users\me\a.txt"), r"C:\Users\me\a.txt");
    }

    #[test]
    fn a_missing_file_is_an_error_and_not_a_window() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("none.txt");
        let missing = missing.to_str().unwrap();
        assert!(Launch::open(missing).start().is_err());
        assert!(revealer(missing).start().is_err());
    }

    #[test]
    fn programs_are_found_by_name() {
        assert!(program("cmd").is_some_and(|p| p.is_absolute()));
        assert_eq!(program("cmd"), program("cmd.exe"));
        assert!(program("happy-bot-missing").is_none());
    }
}
