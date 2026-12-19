//! Reads single entries straight from a Kiwix ZIM archive file, without the
//! reader tool server.
//!
//! The reader (openzim-mcp, `reader.rs`) returns an entry whole, base64 in one
//! MCP reply, and the Rust MCP transport starts one process per call with a
//! 1 MiB reply limit. Pictures, videos, PDF books and the pages of the article
//! view are therefore read here. `locate` finds an entry stored uncompressed
//! (media), so `pages.rs` can serve byte ranges from the file itself. `read`
//! also unpacks an entry from a zstd-compressed cluster, which is how current
//! archives store pages, style sheets and scripts. `main_page` names the
//! archive's front page for the finder's archive-name hits.
//!
//! The layout follows the reference `zim_entries.py` (openZIM major versions 5
//! and 6, little-endian): an 80-byte header; a path pointer list sorted by
//! namespace and path, which allows a binary search; directory entries
//! (`0xffff` MIME marks a redirect naming another entry's index); and clusters
//! whose first byte gives the compression (low four bits, 0 or 1 for none, 5
//! for zstd) and whether blob offsets are 8 bytes wide (bit `0x10`). Only the
//! current naming scheme is understood: content is in namespace `C` and the
//! main page is the redirect `W/mainPage`.
//!
//! Every call opens the file, performs a few dozen positioned reads and closes
//! it; nothing is cached. Calls block and belong on a blocking thread. An xz
//! cluster, an older archive, a missing entry or a split archive give `None`
//! so callers fall back to the reader. A file that is not a ZIM archive, or one
//! cut short, gives `ZimError`. A packed entry is never unpacked beyond the
//! caller's limit.
use std::{
    fs::File,
    io::{self, Read},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
};

const MAGIC: u32 = 0x044D_495A;
const REDIRECT: u16 = 0xFFFF;
const NO_ENTRY: u32 = 0xFFFF_FFFF;
const MAX_REDIRECTS: usize = 8;
const MAX_NAME_BYTES: usize = 64 * 1024;
const MIME_LIST_BYTES: u64 = 64 * 1024;

/// The file is not an archive this module reads, or it ends early; callers
/// treat it like a missing entry.
#[derive(Debug)]
pub(super) struct ZimError;
impl From<io::Error> for ZimError {
    fn from(_: io::Error) -> Self {
        Self
    }
}
type Outcome<T> = Result<T, ZimError>;

/// `size` bytes at `offset` in the file `archive`, of type `mime`.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Located {
    pub archive: PathBuf,
    pub offset: u64,
    pub size: u64,
    pub mime: String,
}
/// One whole entry read from the archive, with its title (its path when the
/// archive gives none).
#[derive(Debug)]
pub(super) struct Entry {
    pub bytes: Vec<u8>,
    pub mime: String,
    pub title: String,
}

struct Dirent {
    namespace: u8,
    path: Vec<u8>,
    title: Vec<u8>,
    mime: u16,
    /// For a redirect, the index of the entry it leads to.
    cluster: u32,
    blob: u32,
}

struct Archive {
    file: File,
    size: u64,
    entries: u32,
    clusters: u32,
    path_pointers: u64,
    cluster_pointers: u64,
    mime_list: u64,
    main: u32,
}
impl Archive {
    fn open(path: &Path) -> Outcome<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut header = [0u8; 80];
        file.read_exact_at(&mut header, 0).map_err(|_| ZimError)?;
        let u32_at = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
        let u64_at = |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().unwrap());
        let major = u16::from_le_bytes([header[4], header[5]]);
        if u32_at(0) != MAGIC || !matches!(major, 5 | 6) {
            return Err(ZimError);
        }
        Ok(Self {
            file,
            size,
            entries: u32_at(24),
            clusters: u32_at(28),
            path_pointers: u64_at(32),
            cluster_pointers: u64_at(48),
            mime_list: u64_at(56),
            main: u32_at(64),
        })
    }
    fn read(&self, position: u64, length: usize) -> Outcome<Vec<u8>> {
        let mut data = vec![0; length];
        self.file
            .read_exact_at(&mut data, position)
            .map_err(|_| ZimError)?;
        Ok(data)
    }
    fn number(&self, position: u64, width: usize) -> Outcome<u64> {
        let data = self.read(position, width)?;
        let mut bytes = [0u8; 8];
        bytes[..width].copy_from_slice(&data);
        Ok(u64::from_le_bytes(bytes))
    }
    fn entry(&self, index: u32) -> Outcome<Dirent> {
        let position = self.number(self.path_pointers + 8 * u64::from(index), 8)?;
        let mut length = 512usize;
        loop {
            let mut data = vec![0; length];
            let got = self.file.read_at(&mut data, position)?;
            data.truncate(got);
            let mime = data
                .get(0..2)
                .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            let start = if mime == REDIRECT { 12 } else { 16 };
            let path_end = data
                .get(start..)
                .and_then(|rest| rest.iter().position(|&b| b == 0))
                .map(|p| start + p);
            let title_end = path_end.and_then(|end| {
                data[end + 1..]
                    .iter()
                    .position(|&b| b == 0)
                    .map(|p| end + 1 + p)
            });
            if let (Some(path_end), Some(title_end)) = (path_end, title_end) {
                let word = |at: usize| u32::from_le_bytes(data[at..at + 4].try_into().unwrap());
                return Ok(Dirent {
                    namespace: data[3],
                    path: data[start..path_end].to_vec(),
                    title: data[path_end + 1..title_end].to_vec(),
                    mime,
                    cluster: word(8),
                    blob: if mime == REDIRECT { 0 } else { word(12) },
                });
            }
            if length >= MAX_NAME_BYTES || got < length {
                return Err(ZimError);
            }
            length *= 4;
        }
    }
    /// The entry with that namespace and path, redirects followed.
    fn find(&self, namespace: u8, path: &[u8]) -> Outcome<Option<Dirent>> {
        let (mut low, mut high) = (0u32, self.entries);
        while low < high {
            let middle = low + (high - low) / 2;
            let entry = self.entry(middle)?;
            match (entry.namespace, entry.path.as_slice()).cmp(&(namespace, path)) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return self.resolved(entry),
            }
        }
        Ok(None)
    }
    fn resolved(&self, mut entry: Dirent) -> Outcome<Option<Dirent>> {
        for _ in 0..MAX_REDIRECTS {
            if entry.mime != REDIRECT {
                return Ok(Some(entry));
            }
            if entry.cluster >= self.entries {
                return Ok(None);
            }
            entry = self.entry(entry.cluster)?;
        }
        Ok(None)
    }
    fn mime_type(&self, number: u16) -> Outcome<String> {
        let length = MIME_LIST_BYTES.min(self.size.saturating_sub(self.mime_list)) as usize;
        let mut data = vec![0; length];
        let got = self.file.read_at(&mut data, self.mime_list)?;
        data.truncate(got);
        let list = data.split(|&b| b == 0).take_while(|name| !name.is_empty());
        Ok(list.clone().nth(usize::from(number)).map_or_else(
            || "application/octet-stream".into(),
            |name| String::from_utf8_lossy(name).into_owned(),
        ))
    }
    fn cluster(&self, cluster: u32) -> Outcome<(u64, u8)> {
        if cluster >= self.clusters {
            return Err(ZimError);
        }
        let start = self.number(self.cluster_pointers + 8 * u64::from(cluster), 8)?;
        Ok((start, self.read(start, 1)?[0]))
    }
    /// `(position, size)` of one blob stored uncompressed, or `None` when its
    /// cluster is compressed.
    fn stored(&self, cluster: u32, blob: u32) -> Outcome<Option<(u64, u64)>> {
        let (start, info) = self.cluster(cluster)?;
        if info & 0x0F > 1 {
            return Ok(None);
        }
        let width = if info & 0x10 != 0 { 8 } else { 4 };
        let table = start + 1;
        let blobs = self.number(table, width)? / width as u64;
        if u64::from(blob) + 1 >= blobs {
            return Err(ZimError);
        }
        let at = table + width as u64 * u64::from(blob);
        let (first, last) = (
            self.number(at, width)?,
            self.number(at + width as u64, width)?,
        );
        if last < first || table.saturating_add(last) > self.size {
            return Err(ZimError);
        }
        Ok(Some((table + first, last - first)))
    }
    /// One blob from a zstd cluster, unpacking only as far as its end, or
    /// `None` for another compression or a blob above `limit` bytes.
    fn packed(&self, cluster: u32, blob: u32, limit: u64) -> Outcome<Option<Vec<u8>>> {
        let (start, info) = self.cluster(cluster)?;
        if info & 0x0F != 5 {
            return Ok(None);
        }
        let width = if info & 0x10 != 0 { 8 } else { 4 };
        let source = io::BufReader::new(PositionedReader {
            file: &self.file,
            at: start + 1,
        });
        let mut stream = zstd::stream::read::Decoder::with_buffer(source)?.single_frame();
        let word = |stream: &mut dyn Read| -> Outcome<u64> {
            let mut bytes = [0u8; 8];
            stream
                .read_exact(&mut bytes[..width])
                .map_err(|_| ZimError)?;
            Ok(u64::from_le_bytes(bytes))
        };
        let first = word(&mut stream)?;
        let blobs = first / width as u64;
        if u64::from(blob) + 1 >= blobs {
            return Err(ZimError);
        }
        let mut offsets = vec![first];
        for _ in 0..=blob {
            offsets.push(word(&mut stream)?);
        }
        let (begin, end) = (offsets[blob as usize], offsets[blob as usize + 1]);
        if end < begin || begin < first {
            return Err(ZimError);
        }
        if end - begin > limit {
            return Ok(None);
        }
        let read_so_far = width as u64 * (u64::from(blob) + 2);
        io::copy(
            &mut (&mut stream).take(begin.saturating_sub(read_so_far)),
            &mut io::sink(),
        )?;
        let mut data = Vec::with_capacity((end - begin) as usize);
        (&mut stream).take(end - begin).read_to_end(&mut data)?;
        if data.len() as u64 != end - begin {
            return Err(ZimError);
        }
        Ok(Some(data))
    }
}
/// Sequential reads from a fixed position of a shared file, for the decoder.
struct PositionedReader<'a> {
    file: &'a File,
    at: u64,
}
impl Read for PositionedReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let got = self.file.read_at(buf, self.at)?;
        self.at += got as u64;
        Ok(got)
    }
}

/// Where the content entry `path` is stored uncompressed in `archive`, or
/// `None` when it is missing or compressed.
pub(super) fn locate(archive: &Path, path: &str) -> Outcome<Option<Located>> {
    let opened = Archive::open(archive)?;
    let Some(entry) = opened.find(b'C', path.as_bytes())? else {
        return Ok(None);
    };
    let Some((offset, size)) = opened.stored(entry.cluster, entry.blob)? else {
        return Ok(None);
    };
    Ok(Some(Located {
        archive: archive.to_owned(),
        offset,
        size,
        mime: opened.mime_type(entry.mime)?,
    }))
}

/// The content entry `path` whole, uncompressed or from a zstd cluster, or
/// `None` when it is missing, larger than `limit` or packed another way.
pub(super) fn read(archive: &Path, path: &str, limit: u64) -> Outcome<Option<Entry>> {
    let opened = Archive::open(archive)?;
    let Some(entry) = opened.find(b'C', path.as_bytes())? else {
        return Ok(None);
    };
    let bytes = match opened.stored(entry.cluster, entry.blob)? {
        Some((_, size)) if size > limit => return Ok(None),
        Some((offset, size)) => opened.read(offset, size as usize)?,
        None => match opened.packed(entry.cluster, entry.blob, limit)? {
            Some(bytes) => bytes,
            None => return Ok(None),
        },
    };
    let title = if entry.title.is_empty() {
        &entry.path
    } else {
        &entry.title
    };
    Ok(Some(Entry {
        bytes,
        mime: opened.mime_type(entry.mime)?,
        title: String::from_utf8_lossy(title).into_owned(),
    }))
}

/// The path of the archive's front page, or "" when it names none or one
/// outside its content.
pub(super) fn main_page(archive: &Path) -> Outcome<String> {
    let opened = Archive::open(archive)?;
    if opened.main == NO_ENTRY || opened.main >= opened.entries {
        return Ok(String::new());
    }
    let entry = opened.resolved(opened.entry(opened.main)?)?;
    Ok(entry
        .filter(|e| e.namespace == b'C')
        .map(|e| String::from_utf8_lossy(&e.path).into_owned())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::super::fixture::{Packing, Zim};
    use super::*;
    const MAX_PACKED: u64 = 64 * 1024 * 1024;

    fn video() -> Vec<u8> {
        (0..40).flat_map(|_| 0u8..=255).collect()
    }
    fn sample(dir: &Path) -> PathBuf {
        Zim::default()
            .file(
                "index",
                "text/html",
                b"<html><head></head><body>front</body></html>",
                Packing::Zstd,
            )
            .file(
                "videos/1/video.webm",
                "video/webm",
                &video(),
                Packing::Plain,
            )
            .file(
                "books/Knots & Splices.pdf",
                "application/pdf",
                b"%PDF-1.4 knots",
                Packing::Plain,
            )
            .file(
                "assets/logo.png",
                "image/png",
                b"\x89PNG logo",
                Packing::Wide,
            )
            .file("Z\u{fc}rich", "image/png", b"\x89PNG city", Packing::Plain)
            .file("old.css", "text/css", b"p{}", Packing::Xz)
            .redirect("Start", "videos/1/video.webm")
            .main("index")
            .write(&dir.join("ted_mul_street-art_2026-09.zim"))
    }
    fn bytes(found: &Located) -> Vec<u8> {
        let mut data = vec![0; found.size as usize];
        File::open(&found.archive)
            .unwrap()
            .read_exact_at(&mut data, found.offset)
            .unwrap();
        data
    }

    #[test]
    fn stored_files_are_found_with_type_size_and_place() {
        let dir = tempfile::tempdir().unwrap();
        let archive = sample(dir.path());
        for (name, mime, data) in [
            ("videos/1/video.webm", "video/webm", video()),
            (
                "books/Knots & Splices.pdf",
                "application/pdf",
                b"%PDF-1.4 knots".to_vec(),
            ),
            ("assets/logo.png", "image/png", b"\x89PNG logo".to_vec()),
            ("Z\u{fc}rich", "image/png", b"\x89PNG city".to_vec()),
        ] {
            let found = locate(&archive, name).unwrap().unwrap();
            assert_eq!(
                (found.mime.as_str(), found.size),
                (mime, data.len() as u64),
                "{name}"
            );
            assert_eq!(bytes(&found), data, "{name}");
        }
        assert_eq!(bytes(&locate(&archive, "Start").unwrap().unwrap()), video());
    }

    #[test]
    fn packed_pages_are_unpacked_and_unknown_packing_falls_back() {
        let dir = tempfile::tempdir().unwrap();
        let archive = sample(dir.path());
        assert!(locate(&archive, "index").unwrap().is_none());
        let page = read(&archive, "index", MAX_PACKED).unwrap().unwrap();
        assert_eq!(page.mime, "text/html");
        assert!(page.bytes.ends_with(b"front</body></html>"));
        assert_eq!(page.title, "index");
        assert!(read(&archive, "index", 4).unwrap().is_none());
        assert!(read(&archive, "old.css", MAX_PACKED).unwrap().is_none());
        assert_eq!(
            read(&archive, "Start", MAX_PACKED).unwrap().unwrap().bytes,
            video()
        );
        for missing in ["videos/1/video", "", "zzz", "Aardvark", "W/mainPage"] {
            assert!(locate(&archive, missing).unwrap().is_none(), "{missing}");
            assert!(
                read(&archive, missing, MAX_PACKED).unwrap().is_none(),
                "{missing}"
            );
        }
    }

    #[test]
    fn the_front_page_is_the_one_the_archive_names() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(main_page(&sample(dir.path())).unwrap(), "index");
        let plain = Zim::default()
            .file("a", "text/plain", b"a", Packing::Plain)
            .write(&dir.path().join("plain.zim"));
        assert_eq!(main_page(&plain).unwrap(), "");
    }

    #[test]
    fn other_files_and_cut_archives_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("notes.zim");
        std::fs::write(&other, b"not an archive at all".repeat(10)).unwrap();
        assert!(locate(&other, "index").is_err());
        assert!(main_page(&other).is_err());
        let archive = sample(dir.path());
        let whole = std::fs::read(&archive).unwrap();
        std::fs::write(&archive, &whole[..120]).unwrap();
        assert!(locate(&archive, "assets/logo.png").is_err());
        assert!(locate(&dir.path().join("absent.zim"), "x").is_err());
    }
}
