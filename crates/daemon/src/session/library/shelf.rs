//! The offline library's archives on this computer: names, folders and who
//! may update them. Port of the reference `offline_library.py`.
//!
//! An archive file is `<book>_<build>.zim` (`wikipedia_en_all_nopic_2026-06`,
//! build `2026-11c` when Kiwix rebuilt it); any other `.zim` name made of
//! book characters is its own book without a build. `archives` lists one or
//! several folders (not their subfolders), newest build of each book first,
//! and `in_use` keeps the newest build of each book in the `library` settings,
//! in the settings' order. `find_folders` names folders that already hold
//! archives: the library's own and Happy Bot's archive folder
//! (`storage::library`), the Kiwix desktop folders, the folders given to any
//! ZIM reader in Happy Bot's tool servers or another AI program's MCP files
//! (`search::discovery`), and the user's Downloads and Documents.
//! `updated_elsewhere` says why Happy Bot must leave a folder alone: another
//! updater's `.update.lock`, or a folder Happy Bot cannot write.
//!
//! Everything here only reads directory listings and file metadata, so it
//! blocks briefly; a folder that cannot be read simply holds no archives.
use crate::session::{platform, search::discovery, storage};
use happy_bot_core::schema::{Config, Library};
use happy_bot_platform::DesktopPlatform;
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

/// The lock Happy Bot's own updater holds in a folder while it downloads.
pub(super) const OWN_LOCK: &str = ".happy-bot-update.lock";
/// The lock another program's updater keeps in a folder it maintains.
const FOREIGN_LOCK: &str = ".update.lock";

static ARCHIVE_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([A-Za-z0-9][A-Za-z0-9._-]*?)_(\d{4}-\d{2}[a-z]?)\.zim$").unwrap()
});

/// Whether `name` is a book name as Kiwix writes them.
pub(super) fn valid_book(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// One archive file: its book, build ("" when not named as Kiwix names its
/// archives) and size in bytes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Archive {
    pub path: PathBuf,
    pub book: String,
    pub build: String,
    pub size: u64,
}
impl Archive {
    pub fn folder(&self) -> PathBuf {
        self.path.parent().map(Path::to_owned).unwrap_or_default()
    }
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
    /// `{path, folder, book, build, size}` as the reference reports it.
    pub fn describe(&self) -> Value {
        json!({"path":self.path,"folder":self.folder(),"book":self.book,"build":self.build,"size":self.size})
    }
}

/// The archive at `path`, when its name is an archive's and it can be read.
pub(super) fn parse(path: &Path) -> Option<Archive> {
    let name = path.file_name()?.to_str()?;
    let (book, build) = if let Some(found) = ARCHIVE_NAME.captures(name) {
        (found[1].to_owned(), found[2].to_owned())
    } else {
        let stem = name.strip_suffix(".zim")?;
        if !valid_book(stem) {
            return None;
        }
        (stem.to_owned(), String::new())
    };
    let size = fs::metadata(path).ok()?.len();
    Some(Archive {
        path: path.to_owned(),
        book,
        build,
        size,
    })
}

/// The archives in `folders`, newest build of each book first.
pub(super) fn archives<P: AsRef<Path>>(folders: &[P]) -> Vec<Archive> {
    let mut seen = BTreeSet::new();
    let mut found = vec![];
    for folder in folders {
        let folder = folder.as_ref();
        if folder.as_os_str().is_empty() || !seen.insert(folder.to_owned()) {
            continue;
        }
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_file()
                && let Some(archive) = parse(&path)
            {
                found.push(archive)
            }
        }
    }
    found.sort_by(|a, b| (&b.book, &b.build).cmp(&(&a.book, &a.build)));
    found
}

/// The newest build of each archive in one folder, one per book.
pub(super) fn newest(folder: &Path) -> Vec<Archive> {
    let mut seen = BTreeSet::new();
    archives(&[folder])
        .into_iter()
        .filter(|a| seen.insert(a.book.clone()))
        .collect()
}

/// The newest build of each book in use that is still on disk, in the
/// settings' order.
pub(super) fn in_use(library: &Library) -> Vec<Archive> {
    let found = archives(&library.folders);
    library
        .books
        .iter()
        .filter_map(|book| found.iter().find(|a| &a.book == book).cloned())
        .collect()
}

/// The `library` settings, which normalization always fills in.
pub(super) fn settings(c: &Config) -> Library {
    c.library.clone().unwrap_or_default()
}

fn reader_folders(command: &str, args: &[String]) -> Vec<PathBuf> {
    let line = format!("{command} {}", args.join(" ")).to_lowercase();
    if !line.contains("zim") {
        return vec![];
    }
    args.iter()
        .filter(|a| a.starts_with('/') && Path::new(a).is_dir())
        .map(PathBuf::from)
        .collect()
}

/// Folders on this computer that hold archives, most likely first, each once.
pub(super) fn find_folders(c: &Config) -> Vec<PathBuf> {
    let home = platform::home();
    let mut folders: Vec<PathBuf> = settings(c).folders.iter().map(PathBuf::from).collect();
    folders.push(storage::library(c));
    for rel in [
        ".local/share/kiwix-desktop",
        ".local/share/kiwix",
        ".var/app/org.kiwix.desktop/data/kiwix-desktop",
    ] {
        folders.push(home.join(rel));
    }
    for entry in c.tool_servers.values() {
        folders.extend(reader_folders(&entry.command, &entry.args));
    }
    for found in discovery::find() {
        let args: Vec<String> = found.entry["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a.as_str().map(str::to_owned))
            .collect();
        folders.extend(reader_folders(
            found.entry["command"].as_str().unwrap_or_default(),
            &args,
        ));
    }
    let standard = platform::Native.folders(&c.folders);
    for name in ["Downloads", "Documents"] {
        if let Some(dir) = standard.get(name) {
            folders.push(PathBuf::from(dir));
        }
    }
    let mut seen = BTreeSet::new();
    folders
        .into_iter()
        .map(|f| f.canonicalize().unwrap_or(f))
        .filter(|f| seen.insert(f.clone()))
        .filter(|f| !archives(&[f]).is_empty())
        .collect()
}

/// Why Happy Bot should not update archives in `folder` itself, or "".
pub(super) fn updated_elsewhere(folder: &Path) -> &'static str {
    if folder.join(FOREIGN_LOCK).exists() {
        return "Another program on this computer keeps these archives up to date.";
    }
    if folder.exists() && nix::unistd::access(folder, nix::unistd::AccessFlags::W_OK).is_err() {
        return "Happy Bot may not write to this folder, so it cannot update the archives in it.";
    }
    ""
}

/// Bytes free where `folder` is, or would be created.
pub(super) fn free_space(folder: &Path) -> u64 {
    let existing = folder
        .ancestors()
        .find(|d| d.exists())
        .unwrap_or(Path::new("/"));
    nix::sys::statvfs::statvfs(existing).map_or(0, |v| {
        v.blocks_available().saturating_mul(v.fragment_size())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(dir: &Path, name: &str) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(name), b"zim").unwrap();
        dir.join(name)
    }

    #[test]
    fn archives_are_read_from_kiwix_names_newest_build_first() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        touch(d, "wikipedia_en_all_nopic_2026-06.zim");
        touch(d, "wikipedia_en_all_nopic_2026-11c.zim");
        touch(d, "my-notes.zim");
        touch(d, "not an archive.zim");
        touch(d, "readme.txt");
        let found = archives(&[d]);
        let names: Vec<_> = found
            .iter()
            .map(|a| (a.book.as_str(), a.build.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("wikipedia_en_all_nopic", "2026-11c"),
                ("wikipedia_en_all_nopic", "2026-06"),
                ("my-notes", "")
            ]
        );
        assert_eq!(found[0].size, 3);
        assert_eq!(found[0].describe()["folder"], d.to_str().unwrap());
    }

    #[test]
    fn the_archives_in_use_are_the_newest_of_each_chosen_book_across_folders() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        touch(&a, "wikipedia_en_all_nopic_2026-06.zim");
        let arch = touch(&b, "archlinux_en_all_maxi_2026-10.zim");
        touch(&b, "gentoo_en_all_maxi_2026-07.zim");
        let library = Library {
            folders: vec![a.to_string_lossy().into(), b.to_string_lossy().into()],
            books: vec![
                "archlinux_en_all_maxi".into(),
                "wikipedia_en_all_nopic".into(),
                "missing".into(),
            ],
            ..Default::default()
        };
        let used = in_use(&library);
        assert_eq!(used.len(), 2);
        assert_eq!(used[0].path, arch);
    }

    #[test]
    fn another_updater_or_a_read_only_folder_means_hands_off() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(updated_elsewhere(dir.path()), "");
        touch(dir.path(), ".update.lock");
        assert!(updated_elsewhere(dir.path()).contains("Another program"));
        assert!(free_space(&dir.path().join("not/yet")) > 0);
        assert!(
            valid_book("unix.stackexchange.com_en_all") && !valid_book("../x") && !valid_book("")
        );
    }
}
