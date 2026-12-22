//! Platform-specific checks for local search. Recheck the target at activation
//! and pass one absolute argument to the desktop opener.
use super::{config_root, data_root, home, runtime_root};
use happy_bot_core::search::{Backend, Candidate, Hit, Kind, Outcome, Problem};
use std::{
    collections::{HashSet, VecDeque},
    env,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

pub fn program(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|file| {
            file.metadata()
                .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
        })
}

pub fn private_roots() -> Vec<PathBuf> {
    let mut roots = vec![config_root().join("happy-bot"), data_root(), runtime_root()];
    roots.extend(
        roots
            .iter()
            .filter_map(|p| p.canonicalize().ok())
            .collect::<Vec<_>>(),
    );
    roots.extend(super::locations::relocated());
    roots.sort();
    roots.dedup();
    roots
}

fn hidden(path: &Path, roots: &[PathBuf]) -> bool {
    ["/proc", "/sys", "/dev"]
        .into_iter()
        .any(|p| path.starts_with(p))
        || roots.iter().any(|root| path.starts_with(root))
}

/// Whether `path`, as written or resolved, lies in a private Happy Bot store
/// or a kernel view of other processes' files.
pub fn protected(path: &Path) -> bool {
    let roots = private_roots();
    hidden(path, &roots) || path.canonicalize().is_ok_and(|p| hidden(&p, &roots))
}

fn valid_location(path: &Path, roots: &[PathBuf]) -> Outcome<(PathBuf, Kind, String)> {
    let invalid = Problem::invalid("Choose an accessible local file or folder.");
    if !path.is_absolute()
        || hidden(path, roots)
        || path
            .to_str()
            .is_none_or(|v| v.starts_with("//") || v.chars().any(char::is_control))
    {
        return Err(invalid);
    }
    let resolved = path
        .canonicalize()
        .map_err(|_| Problem::invalid("That file or folder is no longer available."))?;
    if hidden(&resolved, roots)
        || resolved
            .to_str()
            .is_none_or(|s| s.chars().any(char::is_control))
    {
        return Err(invalid);
    }
    let meta = resolved.metadata().map_err(|_| invalid)?;
    let kind = if meta.is_dir() {
        Kind::Folder
    } else {
        // A hard link to a private file would not be detected by canonicalizing.
        // Desktop entries go through the registered application path, never here.
        if !meta.is_file()
            || meta.nlink() != 1
            || meta.mode() & 0o111 != 0
            || resolved
                .extension()
                .is_some_and(|v| v.eq_ignore_ascii_case("desktop"))
        {
            return Err(invalid);
        }
        Kind::File
    };
    let id = format!(
        "file:{:x}:{:x}:{}",
        meta.dev(),
        meta.ino(),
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

pub fn opener(location: &str, selected: Option<&str>) -> Outcome<(Command, Hit)> {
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

pub fn desktop_opener(location: &str) -> Outcome<Command> {
    let mut cmd = if let Some(path) = program("xdg-open") {
        Command::new(path)
    } else if let Some(path) = program("gio") {
        let mut c = Command::new(path);
        c.arg("open");
        c
    } else {
        return Err(Problem::new(
            "unavailable",
            "Install xdg-open or GIO to open files.",
        ));
    };
    cmd.arg(location);
    Ok(cmd)
}

pub fn web_opener(location: &str) -> Outcome<Command> {
    if location.len() > 8192 || happy_bot_core::site_identity(location).is_none() {
        return Err(Problem::invalid("Choose an HTTP or HTTPS web address."));
    }
    desktop_opener(location)
}

// These are the three index selectors saved by the KDE setup flow.
pub fn index_command(backend: Backend, text: &str, limit: usize) -> Outcome<Command> {
    let words = text.split_whitespace().take(6);
    let mut cmd = match backend {
        Backend::Baloo => {
            let exe = program("baloosearch6").ok_or(Problem::new(
                "unavailable",
                "Baloo search is not installed.",
            ))?;
            let mut c = Command::new(exe);
            c.arg("-l")
                .arg((limit * 4).to_string())
                .arg("-d")
                .arg(home());
            c
        }
        Backend::Plocate => {
            let exe = program("plocate")
                .ok_or(Problem::new("unavailable", "plocate is not installed."))?;
            let mut c = Command::new(exe);
            if let Some(db) = env::var_os("HAPPY_BOT_PLOCATE_DB") {
                if !Path::new(&db).is_absolute() {
                    return Err(Problem::invalid(
                        "Choose an absolute plocate database path.",
                    ));
                }
                c.arg("-d").arg(db);
            }
            c.args(["-i", "-b", "-0", "-l", "2000"]);
            c
        }
        _ => return Err(Problem::invalid("Unsupported file index.")),
    };
    cmd.arg("--").args(words);
    Ok(cmd)
}

fn visible(path: &Path, base: &Path) -> bool {
    path.strip_prefix(base).is_ok_and(|relative| {
        !relative.as_os_str().is_empty()
            && relative.components().all(|v| {
                v.as_os_str().to_str().is_some_and(|s| {
                    !s.starts_with('.')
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

/// Used only when the saved source explicitly selects simple folder search.
/// Never follow symlinks, create an index or run as a fallback after an error.
pub fn folders(text: &str, limit: usize) -> Vec<Candidate> {
    let base = home();
    let words: Vec<_> = text
        .split_whitespace()
        .take(6)
        .map(caseless::default_case_fold_str)
        .collect();
    let deadline = Instant::now() + Duration::from_secs(3);
    let protected = private_roots();
    let mut pending = VecDeque::from([base.clone()]);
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
            if !visible(&path, &base) || hidden(&path, &protected) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_symlink() {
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
