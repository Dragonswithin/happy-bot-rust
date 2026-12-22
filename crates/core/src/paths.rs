//! Decide from its spelling alone whether a path names an ordinary local place.
//!
//! File indexes, tool servers, dropped links and models all supply paths as text.
//! `is_local` answers before anything touches the filesystem, because on Windows
//! the first touch can already do harm: opening `\\server\share` sends the
//! user's sign-in to that server, `\\.\` names devices, `file.txt:stream` names
//! hidden data, `CON` or `COM1` names a device in every folder, and a trailing
//! dot or space names a different file than the one shown. On Linux only a
//! relative path or a control character is refused.
//!
//! This is no permission check. The platform crate still inspects the file, and
//! a drive letter the user connected to a server counts as local.
use std::path::Path;

/// Absolute, printable Unicode and, on Windows, an ordinary name on a lettered drive.
pub fn is_local(path: &Path) -> bool {
    path.is_absolute()
        && path
            .to_str()
            .is_some_and(|s| !s.chars().any(char::is_control))
        && ordinary(path)
}

#[cfg(not(windows))]
fn ordinary(_: &Path) -> bool {
    true
}

#[cfg(windows)]
fn ordinary(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.components().all(|part| match part {
        // `canonicalize` returns the verbatim form of an ordinary drive.
        Component::Prefix(p) => matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)),
        Component::Normal(name) => name.to_str().is_some_and(ordinary_name),
        Component::RootDir | Component::CurDir | Component::ParentDir => true,
    })
}

/// Windows resolves these names in every folder, with any extension.
#[cfg(windows)]
fn ordinary_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let device = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || stem
            .get(..3)
            .is_some_and(|s| s.eq_ignore_ascii_case("COM") || s.eq_ignore_ascii_case("LPT"))
            && matches!(&stem[3..], n if n.chars().count() == 1 && "123456789¹²³".contains(n));
    !device && !name.contains(':') && !name.ends_with(['.', ' '])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn absolute_printable_paths_are_local() {
        for path in ["/", "/home/demo/Café tax.pdf", "/a/../b", "/COM1", "/a:b."] {
            assert!(is_local(Path::new(path)), "{path}");
        }
        for path in ["", "relative", "~/x", "/bad\nname", "C:\\file"] {
            assert!(!is_local(Path::new(path)), "{path}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_ordinary_names_on_a_drive_are_local() {
        for path in [
            r"C:\",
            r"C:\Users\demo\Café tax.pdf",
            "c:/Users/demo/file.txt",
            r"\\?\C:\Users\demo\file.txt",
            r"C:\Users\demo\..\other",
            r"C:\company\console.log",
            r"C:\COM10\LPT.txt",
        ] {
            assert!(is_local(Path::new(path)), "{path}");
        }
        for path in [
            "",
            "relative",
            r"\Users\demo",
            r"C:file.txt",
            r"\\server\share\file.txt",
            "//server/share/file.txt",
            r"\\?\UNC\server\share\file.txt",
            r"\\.\C:\file.txt",
            r"\\.\pipe\name",
            r"\\?\GLOBALROOT\Device\HarddiskVolume1\file.txt",
            r"C:\file.txt:hidden",
            r"C:\file.txt::$DATA",
            r"C:\CON",
            r"C:\folder\nul.txt",
            r"C:\folder\com1.log",
            r"C:\folder\LPT² .txt",
            r"C:\folder\file.txt.",
            r"C:\folder \file.txt",
            "C:\\bad\nname",
        ] {
            assert!(!is_local(Path::new(path)), "{path}");
        }
    }
}
