//! Zip and tar archives: pack into a new archive, unpack into a new folder, list contents.
//!
//! Port of the archive tools of Happy Bot KDE `tools/documents.py`. Inputs are
//! never changed and nothing existing is replaced: outputs are written under a
//! private staging name beside the target and published with
//! `transfer::publish_new`, then journalled as `output_created` so undo moves
//! them to the trash (`outputs`). Packing checks every member against the
//! private stores.
//! Zip uses the `zip` crate; tar uses the `tar` crate with gzip (`flate2`) and
//! zstd (`zstd`); xz and bzip2 streams go through the `xz` and `bzip2` programs,
//! reported as unavailable when missing and not offered on Windows yet. What is
//! unpacked there from a downloaded archive keeps the mark of a download, so
//! Windows still warns about it. Unpacking applies the rules of Python's
//! `tarfile` "data" filter: no absolute names, no `..`, links must stay inside
//! the new folder, no device or pipe entries, and no set-id or group/other
//! write bits. A zip member that would land outside is refused before
//! anything is written.
//!
//! Blocking: all work runs on the blocking pool; a decompressor child is
//! waited for and killed if reading fails.
use super::{
    Fault, Result, Value, gate,
    outputs::{created, existing, new_output, staged},
    paths, required,
};
use crate::session::platform;
use happy_bot_core::paths::is_local;
use happy_bot_platform::disk;
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
};

pub(super) const NAMES: &[&str] = &["create_archive", "extract_archive", "list_archive"];
const MAX_LISTED: usize = 50;

fn walk(source: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    out.push(source.to_path_buf());
    if source.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        let mut items: Vec<_> = fs::read_dir(source)
            .map_err(|e| Fault::failed(format!("could not read {}: {e}", source.display())))?
            .flatten()
            .map(|e| e.path())
            .collect();
        items.sort();
        for item in items {
            walk(&item, out)?;
        }
    }
    Ok(())
}
fn io(e: impl std::fmt::Display) -> Fault {
    Fault::failed(e.to_string())
}
/// The access modes that archives carry, where files have them.
#[cfg(unix)]
mod modes {
    use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};
    pub(super) fn of(file: &Path) -> io::Result<u32> {
        Ok(file.metadata()?.permissions().mode())
    }
    pub(super) fn set(file: &Path, mode: u32) -> io::Result<()> {
        fs::set_permissions(file, fs::Permissions::from_mode(mode))
    }
}
#[cfg(windows)]
mod modes {
    use std::{io, path::Path};
    pub(super) fn of(_: &Path) -> io::Result<u32> {
        Ok(0o644)
    }
    pub(super) fn set(_: &Path, _: u32) -> io::Result<()> {
        Ok(())
    }
}
/// The name of a member as archives write it, with `/` on every system.
fn member_name(name: &Path) -> String {
    let parts: Vec<_> = name
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}
/// Two kinds of compression are left to a program that Linux has.
fn no_program(name: &str) -> Fault {
    Fault::new(
        "unavailable",
        if cfg!(windows) {
            format!("archives compressed with {name} are not supported on Windows yet")
        } else {
            format!("the '{name}' command is not installed")
        },
    )
}
fn pack(sources: &[PathBuf], pending: &Path, kind: &str) -> Result<()> {
    let mut members = vec![];
    for source in sources {
        let mut tree = vec![];
        walk(source, &mut tree)?;
        let base = source.parent().unwrap_or(Path::new("/"));
        for path in tree {
            paths::checked(&path, false)?;
            let name = path.strip_prefix(base).map_err(io)?.to_path_buf();
            members.push((path, name));
        }
    }
    if kind == "zip" {
        let mut zip = zip::ZipWriter::new(File::create_new(pending).map_err(io)?);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (path, name) in members {
            let name = member_name(&name);
            if path.is_dir() {
                zip.add_directory(name, options).map_err(io)?;
            } else if path.is_file() {
                let mode = modes::of(&path).map_err(io)?;
                zip.start_file(name, options.unix_permissions(mode))
                    .map_err(io)?;
                io::copy(&mut File::open(&path).map_err(io)?, &mut zip).map_err(io)?;
            }
        }
        zip.finish().map_err(io)?;
        return Ok(());
    }
    let file = File::create_new(if kind == "xz" {
        pending.with_extension("tar")
    } else {
        pending.to_path_buf()
    })
    .map_err(io)?;
    let writer: Box<dyn Write> = match kind {
        "gz" => Box::new(flate2::write::GzEncoder::new(
            file,
            flate2::Compression::default(),
        )),
        "zst" => Box::new(zstd::Encoder::new(file, 0).map_err(io)?.auto_finish()),
        _ => Box::new(file),
    };
    let mut tar = tar::Builder::new(writer);
    tar.follow_symlinks(false);
    for (path, name) in members {
        tar.append_path_with_name(&path, &name).map_err(io)?;
    }
    tar.into_inner().map_err(io)?.flush().map_err(io)?;
    if kind == "xz" {
        let plain = pending.with_extension("tar");
        let program = platform::files::program("xz").ok_or_else(|| no_program("xz"))?;
        let status = Command::new(program)
            .args(["-z", "-c", "--"])
            .arg(&plain)
            .stdout(File::create_new(pending).map_err(io)?)
            .stderr(Stdio::null())
            .status()
            .map_err(io)?;
        fs::remove_file(&plain).map_err(io)?;
        if !status.success() {
            return Err(Fault::failed("xz could not compress the archive"));
        }
    }
    Ok(())
}
/// A decompressed tar stream and the decompressor child feeding it, if any.
type Stream = (Box<dyn Read>, Option<Child>);
/// A tar stream from `archive`, decompressed as its first bytes say; `None` if it is no tar archive.
fn tar_stream(archive: &Path) -> Result<Option<Stream>> {
    let mut head = [0u8; 6];
    let read = File::open(archive)
        .and_then(|mut f| f.read(&mut head))
        .map_err(io)?;
    let head = &head[..read];
    let external = |name: &str| -> Result<(Box<dyn Read>, Option<Child>)> {
        let program = platform::files::program(name).ok_or_else(|| no_program(name))?;
        let mut child = Command::new(program)
            .args(["-d", "-c", "--"])
            .arg(archive)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(io)?;
        let out = child.stdout.take().ok_or_else(|| io("no output"))?;
        Ok((Box::new(out), Some(child)))
    };
    let file = || File::open(archive).map(BufReader::new).map_err(io);
    let stream: (Box<dyn Read>, Option<Child>) = if head.starts_with(&[0x1f, 0x8b]) {
        (Box::new(flate2::read::GzDecoder::new(file()?)), None)
    } else if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        (
            Box::new(zstd::Decoder::new(File::open(archive).map_err(io)?).map_err(io)?),
            None,
        )
    } else if head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z', 0]) {
        external("xz")?
    } else if head.starts_with(b"BZh") {
        external("bzip2")?
    } else {
        let mut probe = tar::Archive::new(file()?);
        let valid = probe
            .entries()
            .ok()
            .and_then(|mut e| e.next())
            .is_some_and(|first| first.is_ok());
        if !valid {
            return Ok(None);
        }
        (Box::new(file()?), None)
    };
    Ok(Some(stream))
}
fn names(archive: &Path) -> Result<Vec<String>> {
    if let Ok(zip) = zip::ZipArchive::new(File::open(archive).map_err(io)?) {
        return Ok((0..zip.len())
            .filter_map(|i| zip.name_for_index(i).map(str::to_owned))
            .collect());
    }
    let (stream, child) = tar_stream(archive)?.ok_or_else(|| {
        Fault::invalid(format!("{} is not a zip or tar archive", archive.display()))
    })?;
    let mut tar = tar::Archive::new(stream);
    let mut found = vec![];
    for entry in tar.entries().map_err(io)? {
        let entry = entry.map_err(io)?;
        let name = entry
            .path()
            .map_err(io)?
            .to_string_lossy()
            .trim_end_matches('/')
            .to_owned();
        found.push(name);
    }
    if let Some(mut child) = child {
        let _ = child.wait();
    }
    Ok(found)
}
fn unsafe_path(name: &str) -> Fault {
    Fault::invalid(format!(
        "the archive contains an unsafe path ({name}); not extracted"
    ))
}
/// Where a member goes, unless its name leads out of `root` or means something
/// other than an ordinary file to this system.
fn inside(root: &Path, name: &Path) -> Option<PathBuf> {
    if name
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let target = root.join(name);
    (is_local(&target) && disk::within(&paths::resolved(&target), &paths::resolved(root)))
        .then_some(target)
}
/// Where a relative link in `folder` leads, unless that is above the first folder.
fn linked(folder: &Path, link: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in folder.components().chain(link.components()) {
        match part {
            Component::Normal(name) => out.push(name),
            Component::CurDir => (),
            Component::ParentDir if out.pop() => (),
            _ => return None,
        }
    }
    Some(out)
}
fn unpack_zip(archive: &Path, pending: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(archive).map_err(io)?).map_err(io)?;
    for i in 0..zip.len() {
        let name = zip.name_for_index(i).unwrap_or_default().to_owned();
        if inside(pending, Path::new(&name)).is_none() {
            return Err(unsafe_path(&name));
        }
    }
    for i in 0..zip.len() {
        let mut member = zip.by_index(i).map_err(io)?;
        let name = member.name().to_owned();
        let target = inside(pending, Path::new(&name)).ok_or_else(|| unsafe_path(&name))?;
        if member.is_dir() {
            fs::create_dir_all(&target).map_err(io)?;
            continue;
        }
        fs::create_dir_all(target.parent().unwrap_or(pending)).map_err(io)?;
        let mut out = File::create_new(&target).map_err(io)?;
        io::copy(&mut member, &mut out).map_err(io)?;
        if let Some(mode) = member.unix_mode() {
            let _ = modes::set(&target, mode & 0o755 | 0o600);
        }
    }
    Ok(())
}
fn unpack_tar(stream: Box<dyn Read>, pending: &Path) -> Result<()> {
    let mut tar = tar::Archive::new(stream);
    for entry in tar.entries().map_err(io)? {
        let mut entry = entry.map_err(io)?;
        let raw = entry.path().map_err(io)?.into_owned();
        let shown = raw.display().to_string();
        let target = inside(pending, &raw).ok_or_else(|| unsafe_path(&shown))?;
        let kind = entry.header().entry_type();
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io)?;
        }
        if kind.is_dir() {
            fs::create_dir_all(&target).map_err(io)?;
        } else if kind.is_symlink() || kind.is_hard_link() {
            let link = entry
                .link_name()
                .map_err(io)?
                .ok_or_else(|| unsafe_path(&shown))?
                .into_owned();
            if link.is_absolute() {
                return Err(unsafe_path(&shown));
            }
            if kind.is_symlink() {
                let base = raw.parent().unwrap_or(Path::new(""));
                if linked(base, &link)
                    .and_then(|joined| inside(pending, &joined))
                    .is_none()
                {
                    return Err(unsafe_path(&shown));
                }
                disk::link(&link, &target).map_err(io)?;
            } else {
                let original = inside(pending, &link).ok_or_else(|| unsafe_path(&shown))?;
                fs::hard_link(original, &target).map_err(io)?;
            }
        } else if kind.is_file() || kind == tar::EntryType::Continuous {
            entry.unpack(&target).map_err(io)?;
            let mode = entry.header().mode().unwrap_or(0o644);
            let mut safe = mode & 0o755 | 0o600;
            if mode & 0o100 == 0 {
                safe &= !0o111;
            }
            modes::set(&target, safe).map_err(io)?;
        } else if !matches!(
            kind,
            tar::EntryType::XGlobalHeader | tar::EntryType::XHeader
        ) {
            return Err(Fault::invalid(format!(
                "{shown} is a special file; not extracted"
            )));
        }
    }
    Ok(())
}
/// Windows warns before it opens or runs a download. What was unpacked from one
/// must not lose that mark.
#[cfg(windows)]
fn keep_origin(archive: &Path, unpacked: &Path) -> Result<()> {
    use happy_bot_platform::origin;
    let Some(mark) = origin::mark(archive) else {
        return Ok(());
    };
    let mut members = vec![];
    walk(unpacked, &mut members)?;
    for file in members {
        if file.symlink_metadata().is_ok_and(|m| m.is_file()) {
            origin::set_mark(&file, &mark).map_err(io)?;
        }
    }
    Ok(())
}
#[cfg(not(windows))]
fn keep_origin(_: &Path, _: &Path) -> Result<()> {
    Ok(())
}
fn extract(archive: &Path, destination: &Path) -> Result<()> {
    let failed = |e: Fault| {
        if e.code == "unavailable" || e.message.contains("unsafe path") {
            e
        } else {
            Fault::failed(format!(
                "could not extract {}: {}",
                archive.display(),
                e.message
            ))
        }
    };
    staged(destination, |pending| {
        fs::create_dir(pending).map_err(io)?;
        if zip::ZipArchive::new(File::open(archive).map_err(io)?).is_ok() {
            return unpack_zip(archive, pending)
                .and_then(|()| keep_origin(archive, pending))
                .map_err(failed);
        }
        let Some((stream, child)) = tar_stream(archive)? else {
            return Err(Fault::invalid(format!(
                "{} is not a zip or tar archive",
                archive.display()
            )));
        };
        let result = unpack_tar(stream, pending);
        if let Some(mut child) = child {
            if result.is_err() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        result
            .and_then(|()| keep_origin(archive, pending))
            .map_err(failed)
    })
}
pub(super) async fn run(ws: &str, name: &str, args: &Value) -> Result<String> {
    let (ws, name, args) = (ws.to_owned(), name.to_owned(), args.clone());
    let text = gate::commit(move || match name.as_str() {
        "create_archive" => {
            let mut sources = vec![];
            for item in args["paths"].as_array().into_iter().flatten() {
                let source = existing(&ws, item.as_str().unwrap_or(""))?;
                paths::checked(&source, source.is_dir())?;
                sources.push(source);
            }
            if sources.is_empty() {
                return Err(Fault::invalid(
                    "'paths' must list at least one file or folder",
                ));
            }
            let target = paths::path(&ws, required(&args, "archive")?)?;
            new_output(&target)?;
            let lower = target.to_string_lossy().to_lowercase();
            let kind = [
                (".zip", "zip"),
                (".tar.gz", "gz"),
                (".tgz", "gz"),
                (".tar.xz", "xz"),
                (".tar.zst", "zst"),
                (".tar", "tar"),
            ]
            .iter()
            .find(|(end, _)| lower.ends_with(end))
            .map(|(_, kind)| *kind)
            .ok_or_else(|| {
                Fault::invalid(
                    "the archive name must end in .zip, .tar.gz, .tgz, .tar.xz, .tar.zst or .tar",
                )
            })?;
            staged(&target, |pending| pack(&sources, pending, kind))?;
            created(
                "create_archive",
                &target,
                &format!("Packed {} item(s) into", sources.len()),
            )
        }
        "extract_archive" => {
            let archive = existing(&ws, required(&args, "archive")?)?;
            let fallback = archive.parent().unwrap_or(Path::new("/")).join(
                archive
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .split('.')
                    .next()
                    .unwrap_or("archive"),
            );
            let destination = match args["destination"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
            {
                Some(raw) => paths::path(&ws, raw)?,
                None => fallback,
            };
            paths::checked(&destination, true)?;
            new_output(&destination)?;
            extract(&archive, &destination)?;
            let name = archive
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            created(
                "extract_archive",
                &destination,
                &format!("Extracted {name} into"),
            )
        }
        _ => {
            let archive = existing(&ws, required(&args, "archive")?)?;
            let wanted = args["contains"].as_str().unwrap_or("").to_lowercase();
            let found: Vec<_> = names(&archive)?
                .into_iter()
                .filter(|n| n.to_lowercase().contains(&wanted))
                .collect();
            let matching = if wanted.is_empty() {
                String::new()
            } else {
                format!(" matching '{wanted}'")
            };
            let shown = found
                .iter()
                .take(MAX_LISTED * 4)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            Ok(format!("{} entries{matching}:\n{shown}", found.len()))
        }
    })
    .await?;
    Ok(gate::shorten(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(name: &str) {
        let dir = tempfile::tempdir().unwrap();
        let ws = dir.path().to_str().unwrap();
        let folder = dir.path().join("Trip");
        fs::create_dir_all(folder.join("day1")).unwrap();
        fs::write(folder.join("day1/notes.txt"), "harbour").unwrap();
        let target = dir.path().join(name);
        new_output(&target).unwrap();
        staged(&target, |p| {
            pack(
                std::slice::from_ref(&folder),
                p,
                match name.rsplit('.').next().unwrap() {
                    "zip" => "zip",
                    "gz" => "gz",
                    "zst" => "zst",
                    _ => "tar",
                },
            )
        })
        .unwrap();
        let listed = names(&target).unwrap();
        assert!(
            listed.iter().any(|n| n.ends_with("notes.txt")),
            "{listed:?}"
        );
        let out = dir.path().join("out");
        extract(&target, &out).unwrap();
        assert_eq!(
            fs::read_to_string(out.join("Trip/day1/notes.txt")).unwrap(),
            "harbour"
        );
        assert!(extract(&target, &out).is_err(), "never replaces {ws}");
    }
    #[test]
    fn archives_round_trip() {
        for name in ["a.zip", "a.tar.gz", "a.tar.zst", "a.tar"] {
            roundtrip(name);
        }
    }
    #[test]
    fn links_must_stay_inside() {
        let (folder, root) = (Path::new("Trip/day1"), Path::new(""));
        let ends = |path: &str| Some(PathBuf::from(path));
        assert_eq!(
            linked(folder, Path::new("../map.png")),
            ends("Trip/map.png")
        );
        assert_eq!(
            linked(folder, Path::new("./notes.txt")),
            ends("Trip/day1/notes.txt")
        );
        assert_eq!(linked(folder, Path::new("../../../etc/passwd")), None);
        assert_eq!(linked(root, Path::new("..")), None);
        assert_eq!(linked(root, Path::new("/etc/passwd")), None);
    }
    #[cfg(windows)]
    #[test]
    fn names_with_a_meaning_to_windows_are_refused_and_downloads_stay_marked() {
        use happy_bot_platform::origin;
        let dir = tempfile::tempdir().unwrap();
        let archive = |name: &str, member: &str| {
            let path = dir.path().join(name);
            let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
            zip.start_file(member, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"x").unwrap();
            zip.finish().unwrap();
            path
        };
        for (at, member) in ["a.txt:hidden", "NUL", r"..\escape.txt", "a. ", r"C:\a.txt"]
            .into_iter()
            .enumerate()
        {
            let evil = archive(&format!("{at}.zip"), member);
            let error = extract(&evil, &dir.path().join("out")).unwrap_err();
            assert!(
                error.message.contains("unsafe path"),
                "{member} {}",
                error.message
            );
            assert!(!dir.path().join("out").exists());
        }
        let good = archive("good.zip", "folder/a.txt");
        origin::set_mark(&good, b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        extract(&good, &dir.path().join("out")).unwrap();
        let file = dir.path().join("out").join("folder").join("a.txt");
        assert_eq!(origin::mark(&file), origin::mark(&good));
        assert!(origin::mark(&file).is_some());
    }
    #[test]
    fn unsafe_members_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("evil.zip");
        let mut zip = zip::ZipWriter::new(File::create(&archive).unwrap());
        zip.start_file("../escape.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();
        let err = extract(&archive, &dir.path().join("out")).unwrap_err();
        assert!(err.message.contains("unsafe path"), "{}", err.message);
        assert!(!dir.path().join("escape.txt").exists() && !dir.path().join("out").exists());
        let text = dir.path().join("plain.txt");
        fs::write(&text, "not an archive").unwrap();
        assert!(
            names(&text)
                .unwrap_err()
                .message
                .contains("not a zip or tar")
        );
    }
}
