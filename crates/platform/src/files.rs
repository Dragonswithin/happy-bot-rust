//! Checks for local search results. Recheck the target at activation and pass
//! one absolute argument to the desktop opener.
//!
//! `launch` answers for each system which files would run code when opened and
//! how a file is opened. A location is always an ordinary local path
//! (`happy_bot_core::paths`), checked before anything touches it.
#[cfg(windows)]
pub use super::launch::revealer;
pub use super::launch::{
    Launch, desktop_opener, index_command, index_ready, program, runs_code, system_view,
};
use super::{
    data_root,
    disk::{self, canonicalize},
    home,
    launch::{bases, system_index},
    runtime_root, settings_dir,
};
use happy_bot_core::{
    paths::is_local,
    search::{Backend, Candidate, Hit, Kind, Outcome, Problem},
};
use std::{
    collections::{HashSet, VecDeque},
    fs::DirEntry,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub fn private_roots() -> Vec<PathBuf> {
    let mut roots = vec![settings_dir(), data_root(), runtime_root()];
    roots.extend(
        roots
            .iter()
            .filter_map(|p| canonicalize(p).ok())
            .collect::<Vec<_>>(),
    );
    roots.extend(super::locations::relocated());
    roots.sort();
    roots.dedup();
    roots
}

fn hidden(path: &Path, roots: &[PathBuf]) -> bool {
    system_view(path) || roots.iter().any(|root| disk::within(path, root))
}

/// Whether `path`, as written or resolved, lies in a private Happy Bot store
/// or a kernel view of other processes' files.
pub fn protected(path: &Path) -> bool {
    let roots = private_roots();
    hidden(path, &roots) || canonicalize(path).is_ok_and(|p| hidden(&p, &roots))
}

/// Whether an ordinary file has more names, so its path does not say which
/// file it is. A hard link could lead into a private store.
pub fn aliased(path: &Path) -> bool {
    path.is_file() && !disk::facts_at(path).is_ok_and(|f| f.links == 1)
}

fn valid_location(path: &Path, roots: &[PathBuf]) -> Outcome<(PathBuf, Kind, String)> {
    let invalid = Problem::invalid("Choose an accessible local file or folder.");
    if !is_local(path) || path.to_str().is_none_or(|v| v.starts_with("//")) || hidden(path, roots) {
        return Err(invalid);
    }
    let resolved = canonicalize(path)
        .map_err(|_| Problem::invalid("That file or folder is no longer available."))?;
    if hidden(&resolved, roots) || !is_local(&resolved) {
        return Err(invalid);
    }
    let meta = resolved.metadata().map_err(|_| invalid)?;
    let facts = disk::facts_at(&resolved).map_err(|_| invalid)?;
    let kind = if meta.is_dir() {
        Kind::Folder
    } else {
        // A hard link to a private file would not be detected by canonicalizing.
        if !meta.is_file() || facts.links != 1 || runs_code(&resolved, &meta) {
            return Err(invalid);
        }
        Kind::File
    };
    let id = format!(
        "file:{:x}:{:x}:{}",
        facts.volume,
        facts.file,
        resolved.display()
    );
    Ok((resolved, kind, id))
}

pub fn hits(candidates: Vec<Candidate>, limit: usize) -> Vec<Hit> {
    let roots = private_roots();
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter_map(|candidate| {
            let (path, kind, id) = valid_location(&candidate.path, &roots).ok()?;
            if !seen.insert(path.clone()) {
                return None;
            }
            let location = path.to_str()?.to_owned();
            let title = if candidate.title.is_empty() {
                path.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&location)
                    .to_owned()
            } else {
                candidate.title
            };
            Some(Hit {
                id,
                location,
                kind,
                title,
                snippet: candidate.snippet,
            })
        })
        .take(limit)
        .collect()
}

pub fn opener(location: &str, selected: Option<&str>) -> Outcome<(Launch, Hit)> {
    let mut found = hits(vec![Candidate::from(PathBuf::from(location))], 1);
    let hit = found.pop().ok_or(Problem::invalid(
        "That file or folder is unavailable or cannot be opened safely.",
    ))?;
    if selected.is_some_and(|id| id != hit.id) {
        return Err(Problem::invalid(
            "That result changed. Search again before opening it.",
        ));
    }
    Ok((desktop_opener(&hit.location)?, hit))
}

pub fn web_opener(location: &str) -> Outcome<Launch> {
    if location.len() > 8192 || happy_bot_core::site_identity(location).is_none() {
        return Err(Problem::invalid("Choose an HTTP or HTTPS web address."));
    }
    desktop_opener(location)
}

fn visible(path: &Path, base: &Path) -> bool {
    path.strip_prefix(base).is_ok_and(|relative| {
        !relative.as_os_str().is_empty()
            && relative.components().all(|v| {
                v.as_os_str().to_str().is_some_and(|s| {
                    !s.starts_with('.')
                        // Windows hides it by an attribute instead of a dot.
                        && !(cfg!(windows) && s.eq_ignore_ascii_case("AppData"))
                        && !matches!(
                            s,
                            "node_modules"
                                | "__pycache__"
                                | "site-packages"
                                | "venv"
                                | "target"
                                | "build"
                                | "dist"
                        )
                })
            })
    })
}

/// Windows has the attributes of an entry from listing its folder.
fn concealed(entry: &DirEntry) -> bool {
    entry.metadata().is_ok_and(|entry| disk::concealed(&entry))
}

fn rank(mut paths: Vec<PathBuf>, text: &str) -> Vec<Candidate> {
    let phrase = caseless::default_case_fold_str(
        &text
            .split_whitespace()
            .take(6)
            .collect::<Vec<_>>()
            .join(" "),
    );
    paths.sort_by_cached_key(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        (
            !caseless::default_case_fold_str(&name).contains(&phrase),
            path.components().count(),
            path.clone(),
        )
    });
    paths.dedup();
    paths.into_iter().take(256).map(Candidate::from).collect()
}

pub fn indexed_paths(backend: Backend, bytes: &[u8], text: &str) -> Vec<Candidate> {
    let delimiter = if backend == Backend::Plocate {
        0
    } else {
        b'\n'
    };
    let base = home();
    let paths = bytes
        .split(|&v| v == delimiter)
        .filter_map(|raw| std::str::from_utf8(raw).ok())
        .map(PathBuf::from)
        .filter(|p| visible(p, &base))
        .collect();
    rank(paths, text)
}

/// Ask an index that needs no other program (`Backend::in_process`).
pub fn read(backend: Backend, text: &str, limit: usize) -> Outcome<Vec<Candidate>> {
    if backend == Backend::Folders {
        return Ok(folders(text, limit));
    }
    let bases = bases();
    let mut paths = system_index(text, limit * 4)?;
    // One that is gone stays for now. `hits` leaves it out.
    let concealed = |path: &PathBuf| {
        path.symlink_metadata()
            .is_ok_and(|entry| disk::concealed(&entry))
    };
    paths.retain(|path| bases.iter().any(|base| visible(path, base)) && !concealed(path));
    Ok(rank(paths, text))
}

/// Used only when the saved source explicitly selects simple folder search.
/// Never follow symlinks, create an index or run as a fallback after an error.
fn folders(text: &str, limit: usize) -> Vec<Candidate> {
    let bases = bases();
    let words: Vec<_> = text
        .split_whitespace()
        .take(6)
        .map(caseless::default_case_fold_str)
        .collect();
    let deadline = Instant::now() + Duration::from_secs(3);
    let protected = private_roots();
    let mut pending = VecDeque::from(bases.clone());
    let mut paths = Vec::new();
    let mut left = 300_000;
    'walk: while let Some(dir) = pending.pop_front() {
        let Ok(entries) = dir.read_dir() else {
            continue;
        };
        for entry in entries.flatten() {
            if left == 0 || Instant::now() >= deadline || paths.len() >= limit * 4 {
                break 'walk;
            }
            left -= 1;
            let path = entry.path();
            if !bases.iter().any(|base| visible(&path, base)) || hidden(&path, &protected) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() || (cfg!(windows) && concealed(&entry)) {
                continue;
            }
            if kind.is_dir() {
                pending.push_back(path.clone());
            }
            let name = caseless::default_case_fold_str(&entry.file_name().to_string_lossy());
            if words.iter().all(|word| name.contains(word)) {
                paths.push(path);
            }
        }
    }
    rank(paths, text)
}
