//! Folder listings with sizes and dates, and disk usage of a folder or filesystem.
//!
//! Port of `list_directory` and `disk_usage` from Happy Bot KDE
//! `tools/observe.py`, so "what is using my disk space" and "which folder is
//! the biggest" can be answered from the result. A listing gives each entry's
//! kind, modification time and size (folders have none), sorted by name, at
//! most 200 entries. Folder usage runs `du` one level deep on one filesystem
//! and lists the 40 largest members, the folder itself marked; filesystem usage
//! reads `df` and names the device, type, mount point, free, used and total
//! space. The path is the chat project's or an absolute one, checked against
//! the private stores and resolved. A missing `du` or `df` is unavailable.
//! Read-only; the listing runs on the blocking pool.
use super::{Fault, Result, Value, gate, limit, paths, required};
use regex::Regex;
use std::{fs, os::unix::fs::MetadataExt, path::Path, sync::LazyLock};

pub(super) const NAMES: &[&str] = &["list_directory", "disk_usage"];

/// Happy Bot KDE's `_human_size`: 1024-based, one decimal above bytes.
fn human(size: f64, iec: bool) -> String {
    let units = if iec {
        ["B", "KiB", "MiB", "GiB", "TiB"]
    } else {
        ["B", "KB", "MB", "GB", "TB"]
    };
    let mut size = size;
    for (i, unit) in units.iter().enumerate() {
        if size.abs() < 1024.0 || i == units.len() - 1 {
            return if i == 0 {
                format!("{size:.0} {unit}")
            } else {
                format!("{size:.1} {unit}")
            };
        }
        size /= 1024.0;
    }
    unreachable!()
}
fn list(path: &Path, max: usize) -> Result<String> {
    let mut entries: Vec<_> = fs::read_dir(path)
        .map_err(|e| Fault::failed(format!("cannot list {}: {e}", path.display())))?
        .flatten()
        .collect();
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    let mut lines = vec![format!("{} ({} entries)", path.display(), entries.len())];
    for entry in entries.iter().take(max) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(info) = entry.path().symlink_metadata() else {
            lines.push(format!("?     {name}"));
            continue;
        };
        let kind = if info.is_dir() {
            "dir "
        } else if info.is_symlink() {
            "link"
        } else {
            "file"
        };
        let modified = chrono::DateTime::from_timestamp(info.mtime(), 0)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let size = if info.is_dir() {
            String::new()
        } else {
            human(info.size() as f64, false)
        };
        lines.push(format!("{kind}  {modified}  {size:>9}  {name}"));
    }
    if entries.len() > max {
        lines.push(format!("[{} more entries not shown]", entries.len() - max));
    }
    Ok(lines.join("\n"))
}
async fn usage(path: &Path, scope: &str) -> Result<String> {
    let shown = path.display().to_string();
    if scope == "filesystem" {
        let out = gate::outcome("df", &["-PT", "-B1", "--", &shown], 20).await?;
        static ROW: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?m)^(.+?)\s+(\S+)\s+(\d+)\s+(\d+)\s+(-?\d+)\s+\d+%\s+(.+)$")
                .expect("df row")
        });
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let row = ROW.captures(&text).filter(|_| out.success).ok_or_else(|| {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            Fault::failed(if err.is_empty() {
                format!("could not read the filesystem for {shown}")
            } else {
                err
            })
        })?;
        let size = |i: usize| human(row[i].parse::<f64>().unwrap_or(0.0), true);
        return Ok(format!(
            "Filesystem {} ({}) mounted at {}: {} available, {} used, {} total.",
            &row[1],
            &row[2],
            &row[6],
            size(5),
            size(4),
            size(3)
        ));
    }
    if scope != "folder" {
        return Err(Fault::invalid("'scope' must be 'folder' or 'filesystem'"));
    }
    if !path.is_dir() {
        return Err(Fault::invalid(format!("{shown} is not a folder")));
    }
    let args = [
        "--one-file-system",
        "--max-depth=1",
        "--block-size=1",
        "--",
        &shown,
    ];
    let out = gate::outcome("du", &args, 45).await?;
    let mut rows: Vec<(u64, String)> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (size, name) = line.split_once('\t')?;
            Some((size.parse().ok()?, name.to_owned()))
        })
        .collect();
    if rows.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(Fault::failed(if err.is_empty() {
            format!("could not measure {shown}")
        } else {
            err
        }));
    }
    rows.sort_by(|a, b| b.cmp(a));
    Ok(rows
        .iter()
        .take(40)
        .map(|(size, name)| {
            let whole = if *name == shown {
                "  (whole folder)"
            } else {
                ""
            };
            format!("{:>10}  {name}{whole}", human(*size as f64, false))
        })
        .collect::<Vec<_>>()
        .join("\n"))
}
pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<String> {
    let path = paths::path(ws, required(args, "path")?)?;
    let path = path
        .canonicalize()
        .map_err(|e| Fault::failed(format!("cannot read {}: {e}", path.display())))?;
    paths::checked(&path, false)?;
    let text = if name == "list_directory" {
        let max = limit(args, "limit", 100, 200);
        gate::work(move || list(&path, max)).await?
    } else {
        usage(&path, args["scope"].as_str().unwrap_or("folder")).await?
    };
    Ok(gate::shorten(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listings_show_kind_size_and_name() {
        assert_eq!(human(400.0 * 1024.0 * 1024.0, false), "400.0 MB");
        assert_eq!(human(512.0, true), "512 B");
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("Lighthouse-Scans")).unwrap();
        fs::write(dir.path().join("b.txt"), vec![0u8; 2048]).unwrap();
        let text = list(dir.path(), 1).unwrap();
        assert!(text.contains("(2 entries)"));
        assert!(text.ends_with("[1 more entries not shown]"), "{text}");
        let all = list(dir.path(), 5).unwrap();
        assert!(
            all.contains("2.0 KB  b.txt") && all.contains("dir "),
            "{all}"
        );
    }
}
