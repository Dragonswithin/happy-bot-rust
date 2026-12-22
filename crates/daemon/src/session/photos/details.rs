//! A photo's or video's own details, read without decoding the picture:
//! when it was taken, where, and the camera (reference `photo_details.py`).
//!
//! The own photo index (`index.rs`) knows a picture only by what the file
//! says about itself. This module reads EXIF in a TIFF structure
//! (`DateTimeOriginal`, else `DateTimeDigitized`, else `DateTime`; the GPS
//! position; the camera's make and model). EXIF is found inside JPEG
//! (`APP1`), PNG (`eXIf`), WebP (`EXIF`), Fujifilm RAF (its preview JPEG) and
//! the TIFF-based raw formats (DNG, NEF, CR2, ARW, ORF, RW2, PEF, SRW), which
//! are TIFF themselves. HEIF/HEIC/AVIF, Canon CR3 and MP4/MOV/3GP videos use
//! ISO base media boxes, read by `boxes.rs`, which uses this module's TIFF
//! reader.
//!
//! `read(path)` returns `Details`: `taken` is local time as
//! `YYYY-MM-DDTHH:MM:SS` (EXIF has no time zone) or "", `lat`/`lon` decimal
//! degrees or `None` (0,0 counts as unknown), `camera` text with its spaces
//! collapsed or "". Any other file, or a damaged one, gives empty details and
//! never an error; the caller falls back to the file's modification time.
//! Every read is bounded (`MAX_BOX_READ`, `MAX_ENTRIES`, loop limits), so a
//! hostile file costs a few small reads; nothing is written. The file is
//! opened without following a FIFO's writer (`O_NONBLOCK`) and must be a
//! regular file. Blocking; called from the index thread.
use super::boxes;
use chrono::NaiveDate;
use regex::Regex;
use std::{
    collections::HashMap,
    fs::File,
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::Path,
    sync::LazyLock,
};

/// The most read from one structure (an `iloc` table, a `keys` list).
pub(super) const MAX_BOX_READ: u64 = 1 << 20;
pub(super) const MAX_ENTRIES: usize = 1000;
const MAKE: u16 = 0x010F;
const MODEL: u16 = 0x0110;
const DATE_TIME: u16 = 0x0132;
const EXIF_IFD: u16 = 0x8769;
const GPS_IFD: u16 = 0x8825;
const ORIGINAL: u16 = 0x9003;
const DIGITIZED: u16 = 0x9004;
const HEIF_BRANDS: [&[u8]; 10] = [
    b"heic", b"heix", b"heim", b"heis", b"hevc", b"hevx", b"mif1", b"msf1", b"avif", b"avis",
];
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d{4})[:-](\d{1,2})[:-](\d{1,2})[ T] ?(\d{1,2}): ?(\d{1,2}): ?(\d{1,2})")
        .expect("static pattern")
});

/// What a file says about itself; empty fields when it says nothing.
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct Details {
    pub taken: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub camera: String,
}
/// Details found so far inside one structure; `None` means not found.
#[derive(Debug, Default, Clone)]
pub(super) struct Found {
    pub taken: Option<String>,
    pub camera: Option<String>,
    pub place: Option<(f64, f64)>,
}
impl Found {
    /// Take every detail `other` found (the reference's `dict.update`).
    pub fn update(&mut self, other: Found) {
        if other.taken.is_some() {
            self.taken = other.taken;
        }
        if other.camera.is_some() {
            self.camera = other.camera;
        }
        if other.place.is_some() {
            self.place = other.place;
        }
    }
}

/// The file ended or pointed outside itself where a structure should be.
#[derive(Debug)]
pub(super) struct Damaged;
pub(super) type Read<T> = std::result::Result<T, Damaged>;

#[derive(Clone, Copy)]
pub(super) enum Order {
    Little,
    Big,
}
impl Order {
    pub fn u16(self, b: &[u8]) -> Read<u16> {
        let b: [u8; 2] = b.get(..2).ok_or(Damaged)?.try_into().map_err(|_| Damaged)?;
        Ok(match self {
            Order::Little => u16::from_le_bytes(b),
            Order::Big => u16::from_be_bytes(b),
        })
    }
    pub fn u32(self, b: &[u8]) -> Read<u32> {
        let b: [u8; 4] = b.get(..4).ok_or(Damaged)?.try_into().map_err(|_| Damaged)?;
        Ok(match self {
            Order::Little => u32::from_le_bytes(b),
            Order::Big => u32::from_be_bytes(b),
        })
    }
}

/// Positioned reads of one open file.
pub(super) struct Source<'a>(pub &'a File);
impl Source<'_> {
    pub fn at(&self, offset: u64, length: u64) -> Read<Vec<u8>> {
        let mut data = vec![0; usize::try_from(length).map_err(|_| Damaged)?];
        self.0
            .read_exact_at(&mut data, offset)
            .map_err(|_| Damaged)?;
        Ok(data)
    }
    pub fn be32(&self, offset: u64) -> Read<u32> {
        Order::Big.u32(&self.at(offset, 4)?)
    }
}
pub(super) fn add(a: u64, b: u64) -> Read<u64> {
    a.checked_add(b).ok_or(Damaged)
}

// --- EXIF (TIFF structure) ---------------------------------------------------

#[derive(Clone, Copy)]
pub(super) struct Entry {
    kind: u16,
    count: u32,
    inline: [u8; 4],
}
pub(super) type Ifd = HashMap<u16, Entry>;

fn type_size(kind: u16) -> u64 {
    match kind {
        3 => 2,
        4 | 9 => 4,
        5 | 10 => 8,
        _ => 1,
    }
}
fn ifd(f: &Source, base: u64, order: Order, offset: u64) -> Read<Ifd> {
    let start = add(base, offset)?;
    let count = order.u16(&f.at(start, 2)?)? as usize;
    if count > MAX_ENTRIES {
        return Err(Damaged);
    }
    let raw = f.at(start + 2, count as u64 * 12)?;
    let mut entries = HashMap::new();
    for row in raw.as_chunks::<12>().0 {
        let inline = [row[8], row[9], row[10], row[11]];
        let entry = Entry {
            kind: order.u16(&row[2..4])?,
            count: order.u32(&row[4..8])?,
            inline,
        };
        entries.insert(order.u16(&row[..2])?, entry);
    }
    Ok(entries)
}
fn value(f: &Source, base: u64, order: Order, e: &Entry) -> Read<Vec<u8>> {
    let length = type_size(e.kind) * u64::from(e.count);
    if length <= 4 {
        return Ok(e.inline[..length as usize].to_vec());
    }
    f.at(
        add(base, u64::from(order.u32(&e.inline)?))?,
        length.min(4096),
    )
}
fn text(f: &Source, base: u64, order: Order, entries: &Ifd, tag: u16) -> Read<String> {
    let Some(e) = entries.get(&tag).filter(|e| e.kind == 2) else {
        return Ok(String::new());
    };
    let raw = value(f, base, order, e)?;
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    Ok(String::from_utf8_lossy(&raw[..end]).trim().to_owned())
}
fn number(order: Order, e: &Entry) -> Read<u64> {
    Ok(if e.kind == 3 {
        u64::from(order.u16(&e.inline)?)
    } else {
        u64::from(order.u32(&e.inline)?)
    })
}
fn degrees(
    f: &Source,
    base: u64,
    order: Order,
    entries: &Ifd,
    tag: u16,
    reference: u16,
    negative: u8,
) -> Read<Option<f64>> {
    let Some(e) = entries.get(&tag).filter(|e| e.kind == 5 && e.count == 3) else {
        return Ok(None);
    };
    let raw = value(f, base, order, e)?;
    let mut parts = [0f64; 6];
    for (n, part) in parts.iter_mut().enumerate() {
        *part = f64::from(order.u32(raw.get(n * 4..).ok_or(Damaged)?)?);
    }
    if parts[1] == 0. || parts[3] == 0. || parts[5] == 0. {
        return Ok(None);
    }
    let v = parts[0] / parts[1] + parts[2] / parts[3] / 60. + parts[4] / parts[5] / 3600.;
    let sign = match entries.get(&reference) {
        Some(r) => value(f, base, order, r)?.first().copied(),
        None => None,
    };
    Ok(Some(if sign == Some(negative) { -v } else { v }))
}
/// `2023:07:04 15:20:11` (or with `-`, `T`, or the space-padded `16:52: 4`
/// some cameras write) as `2023-07-04T15:20:11`; "" if it is not a real date.
pub(super) fn date(text: &str) -> String {
    let Some(c) = DATE.captures(text.trim()) else {
        return String::new();
    };
    let n = |i: usize| c[i].parse::<u32>().unwrap_or(u32::MAX);
    let year = i32::try_from(n(1)).unwrap_or(0);
    (year >= 1)
        .then(|| NaiveDate::from_ymd_opt(year, n(2), n(3))?.and_hms_opt(n(4), n(5), n(6)))
        .flatten()
        .map(|t| t.format("%Y-%m-%dT%H:%M:%S").to_string())
        .unwrap_or_default()
}
pub(super) fn camera(make: &str, model: &str) -> String {
    let brand = make.to_lowercase();
    let brand = brand.split(' ').next().unwrap_or_default();
    if model.to_lowercase().starts_with(brand) {
        model.to_owned()
    } else {
        [make, model]
            .iter()
            .filter(|p| !p.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    }
}
/// A position, unless it is out of range or exactly 0,0 ("null island").
pub(super) fn place(lat: Option<f64>, lon: Option<f64>) -> Option<(f64, f64)> {
    let (lat, lon) = (lat?, lon?);
    let round = |v: f64| (v * 1e6).round() / 1e6;
    ((-90. ..=90.).contains(&lat) && (-180. ..=180.).contains(&lon) && !(lat == 0. && lon == 0.))
        .then(|| (round(lat), round(lon)))
}
pub(super) fn tiff_start(f: &Source, base: u64) -> Read<(Order, Ifd)> {
    let head = f.at(base, 8)?;
    let order = match &head[..2] {
        b"II" => Order::Little,
        b"MM" => Order::Big,
        _ => return Err(Damaged),
    };
    let first = ifd(f, base, order, u64::from(order.u32(&head[4..8])?))?;
    Ok((order, first))
}
pub(super) fn exif_date(f: &Source, base: u64, order: Order, entries: &Ifd) -> Read<String> {
    for tag in [ORIGINAL, DIGITIZED, DATE_TIME] {
        let found = date(&text(f, base, order, entries, tag)?);
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(String::new())
}
pub(super) fn gps(f: &Source, base: u64, order: Order, entries: &Ifd) -> Read<Option<(f64, f64)>> {
    Ok(place(
        degrees(f, base, order, entries, 2, 1, b'S')?,
        degrees(f, base, order, entries, 4, 3, b'W')?,
    ))
}
/// The details in a TIFF structure starting at `base` (offsets inside it
/// count from there).
pub(super) fn tiff(f: &Source, base: u64) -> Read<Found> {
    let (order, first) = tiff_start(f, base)?;
    let mut found = Found {
        camera: Some(camera(
            &text(f, base, order, &first, MAKE)?,
            &text(f, base, order, &first, MODEL)?,
        )),
        ..Found::default()
    };
    let mut taken = String::new();
    if let Some(e) = first.get(&EXIF_IFD) {
        let exif = ifd(f, base, order, number(order, e)?)?;
        taken = exif_date(f, base, order, &exif)?;
    }
    if taken.is_empty() {
        taken = exif_date(f, base, order, &first)?;
    }
    found.taken = Some(taken);
    if let Some(e) = first.get(&GPS_IFD) {
        let located = ifd(f, base, order, number(order, e)?)?;
        found.place = gps(f, base, order, &located)?;
    }
    Ok(found)
}

// --- Containers that hold EXIF -----------------------------------------------

fn jpeg(f: &Source, base: u64) -> Read<Found> {
    let mut position = add(base, 2)?;
    for _ in 0..MAX_ENTRIES {
        let marker = f.at(position, 4)?;
        if marker[0] != 0xFF {
            return Ok(Found::default());
        }
        if marker[1] == 0xFF {
            position += 1;
            continue;
        }
        if matches!(marker[1], 0xD9 | 0xDA) {
            return Ok(Found::default());
        }
        let length = u64::from(Order::Big.u16(&marker[2..4])?);
        if marker[1] == 0xE1 && f.at(position + 4, 6)? == b"Exif\0\0" {
            return tiff(f, position + 10);
        }
        position = add(position, 2 + length)?;
    }
    Ok(Found::default())
}
fn png(f: &Source, size: u64) -> Read<Found> {
    let mut position = 8u64;
    for _ in 0..100_000 {
        if position + 8 > size {
            break;
        }
        let head = f.at(position, 8)?;
        let length = u64::from(Order::Big.u32(&head)?);
        match &head[4..8] {
            b"eXIf" => return tiff(f, position + 8),
            b"IEND" => break,
            _ => position = add(position, 12 + length)?,
        }
    }
    Ok(Found::default())
}
fn webp(f: &Source, size: u64) -> Read<Found> {
    let mut position = 12u64;
    // Bounded like the other chunk walks; real files have a handful of chunks.
    for _ in 0..100_000 {
        if position + 8 > size {
            break;
        }
        let head = f.at(position, 8)?;
        let length = u64::from(Order::Little.u32(&head[4..8])?);
        if &head[..4] == b"EXIF" {
            let start = position + 8;
            let skip = if f.at(start, 6)? == b"Exif\0\0" { 6 } else { 0 };
            return tiff(f, start + skip);
        }
        position = add(position, 8 + length + (length & 1))?;
    }
    Ok(Found::default())
}
fn raf(f: &Source) -> Read<Found> {
    jpeg(f, u64::from(f.be32(84)?))
}

// --- Entry point -------------------------------------------------------------

fn sniff(f: &Source, size: u64) -> Read<Found> {
    let mut head = vec![0u8; 16];
    let got = f.0.read_at(&mut head, 0).map_err(|_| Damaged)?;
    head.truncate(got);
    let has = |range: std::ops::Range<usize>, what: &[u8]| head.get(range) == Some(what);
    if has(0..3, b"\xff\xd8\xff") {
        jpeg(f, 0)
    } else if has(0..8, b"\x89PNG\r\n\x1a\n") {
        png(f, size)
    } else if has(0..4, b"RIFF") && has(8..12, b"WEBP") {
        webp(f, size)
    } else if has(0..15, b"FUJIFILMCCD-RAW") {
        raf(f)
    } else if has(0..2, b"II") || has(0..2, b"MM") {
        tiff(f, 0)
    } else if has(4..8, b"ftyp") {
        if HEIF_BRANDS.iter().any(|b| has(8..12, b)) {
            boxes::heif(f, size)
        } else {
            boxes::movie(f, size)
        }
    } else if [b"moov", b"mdat", b"wide", b"free", b"skip"]
        .iter()
        .any(|k| has(4..8, *k))
    {
        // QuickTime from before `ftyp`.
        boxes::movie(f, size)
    } else {
        Ok(Found::default())
    }
}
/// The details `path` carries, each empty when not found.
pub(super) fn read(path: &Path) -> Details {
    let opened = File::options()
        .read(true)
        .custom_flags(nix::libc::O_NONBLOCK)
        .open(path);
    let found = opened
        .ok()
        .and_then(|file| {
            let meta = file.metadata().ok().filter(|m| m.is_file())?;
            sniff(&Source(&file), meta.len()).ok()
        })
        .unwrap_or_default();
    Details {
        taken: found.taken.unwrap_or_default(),
        lat: found.place.map(|p| p.0),
        lon: found.place.map(|p| p.1),
        camera: found
            .camera
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    }
}

#[cfg(test)]
#[path = "details_tests.rs"]
mod tests;
