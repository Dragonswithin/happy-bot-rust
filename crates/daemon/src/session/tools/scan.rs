//! Find literal text in the files of a project without another program.
//!
//! `observe::search` asks ripgrep on Linux. Windows usually has none, so this
//! module follows the same rules there: a text without capitals matches any
//! case, hidden and binary files and those over `LARGEST` are left out, and
//! links are not followed. It cannot read `.gitignore`, so it leaves out the
//! folders that tools fill (`FILLED`). Files that are only in the cloud are
//! not downloaded, and Happy Bot's private stores are not read. The walk
//! blocks and stops at `most` matches or at `until`.
use super::paths;
use happy_bot_platform::disk;
use std::{
    fs::OpenOptions,
    io::Read,
    path::{Path, PathBuf},
    time::Instant,
};

const LARGEST: u64 = 2 * 1024 * 1024;
const FILLED: &[&str] = &[
    "__pycache__",
    "build",
    "dist",
    "node_modules",
    "site-packages",
    "target",
    "venv",
];

/// A line with the text: its file, its number from 1, and the line.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Match {
    pub path: PathBuf,
    pub line: usize,
    pub text: String,
}

/// The first `most` matches below `root`, or `None` when time ran out.
pub(super) fn matches(root: &Path, text: &str, most: usize, until: Instant) -> Option<Vec<Match>> {
    let exact = text.chars().any(char::is_uppercase);
    let wanted = if exact {
        text.to_owned()
    } else {
        text.to_lowercase()
    };
    let mut found = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(folder) = pending.pop() {
        let mut entries: Vec<_> = folder.read_dir().into_iter().flatten().flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        let mut folders = Vec::new();
        for entry in entries {
            if Instant::now() >= until {
                return None;
            }
            let (path, name) = (entry.path(), entry.file_name());
            let Ok(meta) = entry.metadata() else { continue };
            if name.to_string_lossy().starts_with('.') || disk::concealed(&meta) {
                continue;
            }
            if meta.is_dir() {
                if !FILLED
                    .iter()
                    .any(|filled| name.eq_ignore_ascii_case(filled))
                {
                    folders.push(path);
                }
                continue;
            }
            if !meta.is_file()
                || meta.len() > LARGEST
                || disk::elsewhere(&meta)
                || paths::checked(&path, false).is_err()
            {
                continue;
            }
            for (at, line) in read(&path).unwrap_or_default().lines().enumerate() {
                let hit = if exact {
                    line.contains(&wanted)
                } else {
                    line.to_lowercase().contains(&wanted)
                };
                if hit {
                    found.push(Match {
                        path: path.clone(),
                        line: at + 1,
                        text: line.to_owned(),
                    });
                    if found.len() == most {
                        return Some(found);
                    }
                }
            }
        }
        // The first folder of the alphabet is looked at first.
        pending.extend(folders.into_iter().rev());
    }
    Some(found)
}
/// The text of a file. Windows programs also write UTF-16, with a mark in front.
fn read(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    disk::open_plain(OpenOptions::new().read(true), path)
        .ok()?
        .take(LARGEST)
        .read_to_end(&mut bytes)
        .ok()?;
    let wide = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<_> = bytes[2..].as_chunks().0.iter().map(|&b| unit(b)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes.as_slice() {
        [0xff, 0xfe, ..] => Some(wide(u16::from_le_bytes)),
        [0xfe, 0xff, ..] => Some(wide(u16::from_be_bytes)),
        _ if bytes.contains(&0) => None,
        _ => Some(String::from_utf8_lossy(&bytes).into_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

    #[test]
    fn text_is_found_like_a_developer_expects() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for folder in ["src", "node_modules", ".git"] {
            fs::create_dir(root.join(folder)).unwrap();
            fs::write(root.join(folder).join("a.rs"), "x\nlet Harbour = 1;\n").unwrap();
        }
        fs::write(root.join("picture.bin"), b"harbour\0").unwrap();
        let wide = "harbour".encode_utf16().flat_map(u16::to_le_bytes);
        let wide: Vec<_> = [0xff, 0xfe].into_iter().chain(wide).collect();
        fs::write(root.join("wide.txt"), wide).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        let find = |text: &str, most: usize| -> Vec<(String, usize)> {
            matches(root, text, most, until)
                .unwrap()
                .into_iter()
                .map(|m| {
                    let name = m.path.strip_prefix(root).unwrap().display().to_string();
                    (name.replace('\\', "/"), m.line)
                })
                .collect()
        };
        let source = ("src/a.rs".to_owned(), 2);
        let all = [("wide.txt".to_owned(), 1), source.clone()];
        assert_eq!(find("harbour", 9), all);
        assert_eq!(find("Harbour", 9), [source]);
        assert_eq!(find("harbour", 1).len(), 1);
        assert!(find("missing", 9).is_empty());
        assert!(matches(root, "x", 9, Instant::now()).is_none());
    }
}
