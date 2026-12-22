//! Documents and folders that were opened lately, from Windows' own list.
//!
//! Windows keeps a shortcut for each one in the user's "Recent" folder, unless
//! the user switched that off. Only the path written in a shortcut is read.
//! Nothing is looked up, so a shortcut to another computer contacts no one.
//! `files` checks each path before it is shown. The calls block.
use super::com;
use std::{
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};
use windows::{
    Win32::{
        Foundation::MAX_PATH,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
        UI::Shell::{
            FOLDERID_Recent, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
        },
    },
    core::{HSTRING, Interface, Result},
};

/// Shortcuts to read at most, the latest first.
const READ: usize = 60;

/// Paths with the time of their last use, in seconds since 1970, latest first.
pub fn documents() -> Vec<(PathBuf, f64)> {
    let _com = com::Apartment::enter();
    // SAFETY: Windows allocates the path, which `text` frees.
    let folder = unsafe { SHGetKnownFolderPath(&FOLDERID_Recent, KF_FLAG_DEFAULT, None) };
    let Some(items) = folder
        .ok()
        .and_then(com::text)
        .and_then(|folder| Path::new(&folder).read_dir().ok())
    else {
        return Vec::new();
    };
    let mut links: Vec<_> = items
        .take(4096)
        .flatten()
        .filter_map(|item| {
            let path = item.path();
            let used = item.metadata().ok()?.modified().ok()?;
            let used = used.duration_since(UNIX_EPOCH).ok()?.as_secs_f64();
            path.extension()?
                .eq_ignore_ascii_case("lnk")
                .then_some((path, used))
        })
        .collect();
    links.sort_by(|a, b| b.1.total_cmp(&a.1));
    links
        .into_iter()
        .take(READ)
        .filter_map(|(link, used)| Some((target(&link).ok()??, used)))
        .collect()
}
/// The path written in a shortcut, without asking whether it exists.
fn target(link: &Path) -> Result<Option<PathBuf>> {
    let mut path = [0; MAX_PATH as usize];
    // SAFETY: the buffer states its size, and the interfaces are owned here.
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shortcut
            .cast::<IPersistFile>()?
            .Load(&HSTRING::from(link), STGM_READ)?;
        shortcut.GetPath(&mut path, std::ptr::null_mut(), 0)?;
    }
    let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Ok(String::from_utf16(&path[..end])
        .ok()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_tells_its_path_without_a_lookup() {
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("Report.lnk");
        let missing = r"C:\happy-bot-missing\Report 2026.txt";
        let _com = com::Apartment::enter();
        // SAFETY: the strings outlive the calls.
        unsafe {
            let shortcut: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            shortcut.SetPath(&HSTRING::from(missing)).unwrap();
            shortcut
                .cast::<IPersistFile>()
                .unwrap()
                .Save(&HSTRING::from(link.as_path()), true)
                .unwrap();
        }
        assert_eq!(target(&link).unwrap(), Some(PathBuf::from(missing)));
        assert!(target(&dir.path().join("none.lnk")).is_err());
    }
}
