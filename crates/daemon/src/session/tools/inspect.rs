//! Read-only file inspection: compare two files or folders, find duplicates, find files by size and age.
//!
//! Port of `compare`, `find_duplicates` and `find_files` from Happy Bot KDE
//! `tools/documents.py`. Nothing is changed. Walks skip hidden folders, do not
//! follow folder links, silently leave out members inside Happy Bot's private
//! stores (`paths::checked`) and stop after `MAX_WALK` files, saying so.
//! Duplicates are grouped by size and then by SHA-256 of the contents. Two
//! text files are compared with GNU diff's unified format and one line of
//! context (the reference uses Python's `difflib` with the same layout); a
//! folder comparison is top-level only, like Python's `filecmp.dircmp`, with
//! its default ignore list. A missing `diff` program is reported as unavailable.
//! On Windows `differences` does the work of that program, and files that are
//! only in the cloud are never opened.
//!
//! Blocking: walks and hashing run on the blocking pool.
use super::{Fault, Result, Value, gate, listing::modified, outputs::existing, paths, required};
use happy_bot_platform::disk;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub(super) const NAMES: &[&str] = &["compare", "find_duplicates", "find_files"];
const MAX_WALK: usize = 200_000;
const MAX_LISTED: usize = 50;
const IGNORED: &[&str] = &[
    "RCS",
    "CVS",
    "tags",
    ".git",
    ".hg",
    ".bzr",
    "_darcs",
    "__pycache__",
];

/// Files under `folder`, skipping hidden folders and private stores; also how many were seen.
fn walk(folder: &Path) -> (Vec<PathBuf>, usize) {
    let mut found = vec![];
    let mut seen = 0;
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(list) = fs::read_dir(&dir) else {
            continue;
        };
        let mut items: Vec<_> = list.flatten().collect();
        items.sort_by_key(|i| i.file_name());
        for item in items {
            let Ok(kind) = item.file_type() else { continue };
            if kind.is_dir() {
                if !item.file_name().to_string_lossy().starts_with('.') {
                    pending.push(item.path());
                }
                continue;
            }
            seen += 1;
            if seen > MAX_WALK {
                return (found, MAX_WALK);
            }
            if paths::checked(&item.path(), false).is_ok() {
                found.push(item.path());
            }
        }
    }
    (found, seen)
}
fn digest(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let mut hash = Sha256::new();
    let mut block = vec![0; 1 << 20];
    loop {
        match file.read(&mut block).ok()? {
            0 => break,
            n => hash.update(&block[..n]),
        }
    }
    Some(crate::session::store::hex(&hash.finalize()))
}
fn duplicates(folder: &Path) -> String {
    let (files, _) = walk(folder);
    let walked = files.len();
    let mut by_size: BTreeMap<u64, Vec<PathBuf>> = BTreeMap::new();
    for path in files {
        if let Ok(m) = path.symlink_metadata()
            && m.is_file()
            && m.len() > 0
            && !disk::elsewhere(&m)
        {
            by_size.entry(m.len()).or_default().push(path);
        }
    }
    let mut groups: Vec<(u64, Vec<PathBuf>)> = vec![];
    for (size, list) in by_size.into_iter().filter(|(_, l)| l.len() > 1) {
        let mut same: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for path in list {
            if let Some(hash) = digest(&path) {
                same.entry(hash).or_default().push(path);
            }
        }
        groups.extend(
            same.into_values()
                .filter(|g| g.len() > 1)
                .map(|g| (size, g)),
        );
    }
    groups.sort_by_key(|(size, g)| std::cmp::Reverse(size * g.len() as u64));
    if groups.is_empty() {
        return format!(
            "No duplicate files in {} ({walked} files checked).",
            folder.display()
        );
    }
    let mut lines = vec![format!(
        "{} sets of identical files (largest waste first; keep one of each):",
        groups.len()
    )];
    for (size, group) in groups.iter().take(MAX_LISTED) {
        let names: Vec<_> = group.iter().map(|p| p.display().to_string()).collect();
        lines.push(format!("- {} KB each: {}", size / 1024, names.join(" | ")));
    }
    if walked >= MAX_WALK {
        lines.push(format!("[stopped after {MAX_WALK} files]"));
    }
    lines.join("\n")
}
fn date(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}
fn matching(folder: &Path, args: &Value) -> String {
    let minimum = args["min_size_mb"].as_f64().unwrap_or(0.0) * 1024.0 * 1024.0;
    let older = args["older_than_days"].as_f64().filter(|d| *d != 0.0);
    let newer = args["newer_than_days"].as_f64().filter(|d| *d != 0.0);
    let extensions: Vec<String> = args["extensions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|e| e.to_lowercase().trim_start_matches('.').to_owned())
        .collect();
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let mut found = vec![];
    for path in walk(folder).0 {
        let Ok(info) = path.metadata() else { continue };
        let age = (now - modified(&info) as f64) / 86400.0;
        if (info.len() as f64) < minimum
            || older.is_some_and(|d| age < d)
            || newer.is_some_and(|d| age > d)
        {
            continue;
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !extensions.is_empty() && !extensions.contains(&ext) {
            continue;
        }
        found.push((info.len(), modified(&info), path));
    }
    if minimum > 0.0 {
        found.sort_by_key(|(size, _, _)| std::cmp::Reverse(*size));
    } else {
        found.sort_by_key(|(_, time, _)| std::cmp::Reverse(*time));
    }
    if found.is_empty() {
        return "No files match.".into();
    }
    let lines: Vec<_> = found
        .iter()
        .take(MAX_LISTED)
        .map(|(size, time, path)| {
            format!(
                "{:.1} MB  {}  {}",
                *size as f64 / 1_048_576.0,
                date(*time),
                path.display()
            )
        })
        .collect();
    let head = if found.len() > MAX_LISTED {
        format!("; the first {MAX_LISTED}:")
    } else {
        ":".into()
    };
    format!("{} files match{head}\n{}", found.len(), lines.join("\n"))
}
fn same_contents(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (a.metadata(), b.metadata()) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (File::open(a), File::open(b)) else {
        return false;
    };
    let (mut ba, mut bb) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let (Ok(na), Ok(nb)) = (fa.read(&mut ba), fb.read(&mut bb)) else {
            return false;
        };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
}
fn shallow_same(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (a.metadata(), b.metadata()) else {
        return false;
    };
    let time = |m: &fs::Metadata| m.modified().ok();
    (ma.len() == mb.len() && time(&ma).is_some() && time(&ma) == time(&mb)) || same_contents(a, b)
}
fn folders(first: &Path, second: &Path) -> String {
    let names = |dir: &Path| -> BTreeMap<String, PathBuf> {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(n, _)| !IGNORED.contains(&n.as_str()))
            .collect()
    };
    let (left, right) = (names(first), names(second));
    let only = |a: &BTreeMap<String, PathBuf>, b: &BTreeMap<String, PathBuf>| {
        let list: Vec<_> = a.keys().filter(|k| !b.contains_key(*k)).cloned().collect();
        if list.is_empty() {
            "nothing".into()
        } else {
            list.join(", ")
        }
    };
    let (mut different, mut same) = (vec![], 0);
    for (name, a) in &left {
        if let Some(b) = right.get(name)
            && a.is_file()
            && b.is_file()
        {
            if shallow_same(a, b) {
                same += 1;
            } else {
                different.push(name.clone());
            }
        }
    }
    format!(
        "Only in {}: {}\nOnly in {}: {}\nDifferent: {}\nIdentical: {same} files (top level only)",
        first.display(),
        only(&left, &right),
        second.display(),
        only(&right, &left),
        if different.is_empty() {
            "nothing".into()
        } else {
            different.join(", ")
        }
    )
}
fn utf8(path: &Path) -> bool {
    let mut data = vec![];
    File::open(path)
        .and_then(|f| f.take(64 * 1024 * 1024).read_to_end(&mut data))
        .is_ok()
        && std::str::from_utf8(&data).is_ok()
}
async fn compare(ws: &str, args: &Value) -> Result<String> {
    let first = existing(ws, required(args, "first")?)?;
    let second = existing(ws, required(args, "second")?)?;
    if first.is_dir() && second.is_dir() {
        return gate::work(move || Ok(folders(&first, &second))).await;
    }
    if first.is_dir() || second.is_dir() {
        return Err(Fault::invalid("compare two files or two folders"));
    }
    let (a, b) = (first.clone(), second.clone());
    let (same, text) =
        gate::work(move || Ok((same_contents(&a, &b), utf8(&a) && utf8(&b)))).await?;
    if same {
        return Ok("The files are identical.".into());
    }
    if !text {
        let size = |p: &Path| p.metadata().map(|m| m.len()).unwrap_or(0);
        return Ok(format!(
            "The files differ (they are not text; sizes {} and {} bytes).",
            size(&first),
            size(&second)
        ));
    }
    let lines: Vec<_> = differences(first, second)
        .await?
        .lines()
        .filter(|l| !l.starts_with("\\ No newline"))
        .take(400)
        .map(str::to_owned)
        .collect();
    Ok(lines.join("\n"))
}
#[cfg(windows)]
async fn differences(first: PathBuf, second: PathBuf) -> Result<String> {
    gate::work(move || {
        let text = |path: &Path| {
            fs::read_to_string(path).map_err(|_| Fault::failed("The files could not be compared."))
        };
        let names = (&*first.to_string_lossy(), &*second.to_string_lossy());
        Ok(super::differences::unified(
            &text(&first)?,
            &text(&second)?,
            names,
        ))
    })
    .await
}
#[cfg(target_os = "linux")]
async fn differences(first: PathBuf, second: PathBuf) -> Result<String> {
    let (f, s) = (first.to_string_lossy(), second.to_string_lossy());
    let out = gate::outcome(
        "diff",
        &["-U1", "--label", &f, "--label", &s, "--", &f, &s],
        30,
    )
    .await?;
    if out.code != Some(1) {
        return Err(Fault::failed("diff could not compare the files"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<String> {
    let text = match name {
        "compare" => compare(ws, args).await?,
        "find_duplicates" => {
            let folder = existing(ws, required(args, "folder")?)?;
            gate::work(move || Ok(duplicates(&folder))).await?
        }
        _ => {
            let folder = existing(ws, required(args, "folder")?)?;
            let args = args.clone();
            gate::work(move || Ok(matching(&folder, &args))).await?
        }
    };
    Ok(gate::shorten(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn duplicates_sizes_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("a/.hidden")).unwrap();
        fs::write(root.join("a/one.txt"), "same contents").unwrap();
        fs::write(root.join("two.txt"), "same contents").unwrap();
        fs::write(root.join("a/.hidden/three.txt"), "same contents").unwrap();
        fs::write(root.join("big.img"), vec![0u8; 2 * 1024 * 1024]).unwrap();
        let text = duplicates(root);
        assert!(text.starts_with("1 sets of identical files"), "{text}");
        assert!(!text.contains("three.txt"));
        let big = matching(root, &json!({"min_size_mb":1}));
        assert!(
            big.starts_with("1 files match:") && big.contains("2.0 MB"),
            "{big}"
        );
        assert_eq!(
            matching(root, &json!({"extensions":[".pdf"]})),
            "No files match."
        );
        fs::create_dir(root.join("b")).unwrap();
        fs::write(root.join("b/one.txt"), "other").unwrap();
        fs::write(root.join("b/new.txt"), "x").unwrap();
        let report = folders(&root.join("a"), &root.join("b"));
        assert!(
            report.contains("Only in") && report.contains(": .hidden"),
            "{report}"
        );
        assert!(report.contains("Different: one.txt"));
    }
}
