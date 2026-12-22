//! The mark Windows keeps on a file that came from the internet.
//!
//! Browsers and mail programs write it into a hidden part of the file named
//! `Zone.Identifier` (Microsoft, "Zone.Identifier Stream Name"). Windows warns
//! before such a file is opened or run, and Office opens it protected. So
//! whatever is unpacked from a marked archive needs the same mark, and the
//! assistant can tell where a download came from. A drive that cannot keep
//! hidden parts, such as a USB stick, has no marks. All calls are short and block.
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

/// Larger than any address a browser accepts.
const LARGEST: u64 = 64 * 1024;

fn hidden_part(path: &Path) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(":Zone.Identifier");
    name.into()
}
/// The mark of a file, when it has one.
pub fn mark(path: &Path) -> Option<Vec<u8>> {
    let mut mark = Vec::new();
    File::open(hidden_part(path))
        .and_then(|part| part.take(LARGEST).read_to_end(&mut mark))
        .ok()?;
    (!mark.is_empty()).then_some(mark)
}
/// Give a file the mark of another one.
pub fn set_mark(path: &Path, mark: &[u8]) -> io::Result<()> {
    fs::write(hidden_part(path), mark)
}
/// The addresses in a mark: the page (`referrer`) and the file (`origin`).
pub fn addresses(mark: &[u8]) -> Vec<(&'static str, String)> {
    let text = String::from_utf8_lossy(mark);
    [("origin", "HostUrl="), ("referrer", "ReferrerUrl=")]
        .into_iter()
        .filter_map(|(label, key)| {
            let value = text
                .lines()
                .find_map(|line| line.trim().strip_prefix(key))?;
            (!value.is_empty()).then(|| (label, value.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_read_and_passed_on() {
        let dir = tempfile::tempdir().unwrap();
        let (archive, file) = (dir.path().join("a.zip"), dir.path().join("b.txt"));
        fs::write(&archive, "x").unwrap();
        fs::write(&file, "y").unwrap();
        assert_eq!(mark(&archive), None);
        let zone = "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://example.org/\r\n\
                    HostUrl=https://example.org/a.zip?b=c\r\n";
        set_mark(&archive, zone.as_bytes()).unwrap();
        let found = mark(&archive).unwrap();
        assert_eq!(
            addresses(&found),
            [
                ("origin", "https://example.org/a.zip?b=c".to_owned()),
                ("referrer", "https://example.org/".to_owned()),
            ]
        );
        set_mark(&file, &found).unwrap();
        assert_eq!(mark(&file), Some(found));
        assert_eq!(fs::read_to_string(&file).unwrap(), "y");
        assert_eq!(addresses(b"[ZoneTransfer]\r\nZoneId=3\r\n"), []);
    }
}
