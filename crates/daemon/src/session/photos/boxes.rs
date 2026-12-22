//! Photo and video details kept in ISO base media boxes (reference
//! `photo_details.py` `_boxes`, `_iloc`, `_heif`, `_movie`, `_apple_keys` and
//! `_canon`), for `details::read`.
//!
//! - HEIF/HEIC/AVIF (`heif`): the `Exif` item named in the `meta` box's
//!   `iinf`, located by its first `iloc` extent (in the file, or in `idat`
//!   for construction method 1), is a TIFF structure after its header offset.
//! - MP4, MOV and 3GP (`movie`): the `mvhd` creation time (UTC, shown in this
//!   computer's time zone, kept only between 1990 and next year), GPS from
//!   `©xyz` (Android) or Apple's `com.apple.quicktime.*` keys in `meta`,
//!   which also give the local creation date and the camera.
//! - Canon CR3 shares the format: its `uuid` box holds `CMT1` (the camera and
//!   date), `CMT2` (the EXIF date) and `CMT4` (GPS) as TIFF structures.
//!
//! `Boxes` walks one level lazily, so a damaged box after the one wanted is
//! never read. Every walk has a step limit and every read a size limit
//! (`details::MAX_BOX_READ`, 4 KiB for a value, 256 bytes for `©xyz`).
use super::details::{
    Damaged, Found, MAX_BOX_READ, MAX_ENTRIES, Order, Read, Source, add, camera, date, exif_date,
    gps, place, tiff, tiff_start,
};
use chrono::{DateTime, Datelike, Local};
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

/// 1904-01-01 UTC, QuickTime's epoch, in Unix seconds.
const QUICKTIME_EPOCH: i64 = -2_082_844_800;
static ISO6709: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([+-]\d+(?:\.\d+)?)([+-]\d+(?:\.\d+)?)").expect("static pattern")
});

/// One level of boxes between two offsets: `(type, content start, box end)`.
struct Boxes {
    position: u64,
    end: u64,
    steps: u32,
}
impl Boxes {
    fn new(start: u64, end: u64) -> Self {
        Boxes {
            position: start,
            end,
            steps: 0,
        }
    }
    fn next(&mut self, f: &Source) -> Read<Option<([u8; 4], u64, u64)>> {
        self.steps += 1;
        if self.steps > 100_000 || add(self.position, 8)? > self.end {
            return Ok(None);
        }
        let head = f.at(self.position, 8)?;
        let kind: [u8; 4] = head[4..8].try_into().map_err(|_| Damaged)?;
        let (mut size, mut header) = (u64::from(Order::Big.u32(&head)?), 8);
        if size == 1 {
            let wide: [u8; 8] = f
                .at(self.position + 8, 8)?
                .try_into()
                .map_err(|_| Damaged)?;
            (size, header) = (u64::from_be_bytes(wide), 16);
        } else if size == 0 {
            size = self.end - self.position;
        }
        if size < header || add(self.position, size)? > self.end {
            return Ok(None);
        }
        let found = (kind, self.position + header, self.position + size);
        self.position += size;
        Ok(Some(found))
    }
    /// The first box of `kind` at this level.
    fn find(mut self, f: &Source, kind: &[u8; 4]) -> Read<Option<(u64, u64)>> {
        while let Some((k, start, stop)) = self.next(f)? {
            if &k == kind {
                return Ok(Some((start, stop)));
            }
        }
        Ok(None)
    }
}

/// An `iloc` box's items: `{item id: (construction method, offset, length)}`
/// of their first extent.
fn iloc(data: &[u8]) -> Read<HashMap<u64, (u64, u64)>> {
    let mut position = 4usize;
    let version = *data.first().ok_or(Damaged)?;
    let mut take = |width: u64| -> Read<u64> {
        let width = usize::try_from(width).map_err(|_| Damaged)?;
        let bytes = data.get(position..position + width).ok_or(Damaged)?;
        position += width;
        bytes.iter().try_fold(0u64, |n, b| {
            n.checked_mul(256)
                .and_then(|n| n.checked_add(u64::from(*b)))
                .ok_or(Damaged)
        })
    };
    let sizes = take(2)?;
    let (offset_size, length_size, base_size) = (sizes >> 12, (sizes >> 8) & 15, (sizes >> 4) & 15);
    let index_size = if matches!(version, 1 | 2) {
        sizes & 15
    } else {
        0
    };
    let wide = if version < 2 { 2 } else { 4 };
    let mut found = HashMap::new();
    for _ in 0..take(wide)?.min(10_000) {
        let item = take(wide)?;
        let method = if matches!(version, 1 | 2) {
            take(2)? & 15
        } else {
            0
        };
        take(2)?; // data reference index
        let base = take(base_size)?;
        let mut first = None;
        for _ in 0..take(2)? {
            take(index_size)?;
            let (offset, length) = (take(offset_size)?, take(length_size)?);
            first = first.or(Some((method, add(base, offset)?, length)));
        }
        if let Some((method, offset, _length)) = first {
            found.insert(item, (method, offset));
        }
    }
    Ok(found)
}

pub(super) fn heif(f: &Source, size: u64) -> Read<Found> {
    let Some((meta_start, meta_stop)) = Boxes::new(0, size).find(f, b"meta")? else {
        return Ok(Found::default());
    };
    let (mut exif_items, mut locations, mut idat) = (vec![], HashMap::new(), 0u64);
    // `meta` is a full box: its version and flags come first.
    let mut level = Boxes::new(meta_start + 4, meta_stop);
    while let Some((kind, start, stop)) = level.next(f)? {
        match &kind {
            b"iinf" => {
                let version = f.at(start, 1)?[0];
                let skip = if version == 0 { 2 } else { 4 };
                let mut entries = Boxes::new(start + 4 + skip, stop);
                while let Some((entry, entry_start, _end)) = entries.next(f)? {
                    let entry_version = f.at(entry_start, 1)?[0];
                    if &entry == b"infe" && entry_version >= 2 {
                        let width = if entry_version == 2 { 2 } else { 4 };
                        let head = f.at(entry_start + 4, width + 6)?;
                        let width = width as usize;
                        if &head[width + 2..] == b"Exif" {
                            let id = head[..width]
                                .iter()
                                .fold(0u64, |n, b| n * 256 + u64::from(*b));
                            exif_items.push(id);
                        }
                    }
                }
            }
            b"iloc" => locations = iloc(&f.at(start, (stop - start).min(MAX_BOX_READ))?)?,
            b"idat" => idat = start,
            _ => {}
        }
    }
    for item in exif_items {
        if let Some((method, offset)) = locations.get(&item) {
            let offset = if *method == 1 {
                add(*offset, idat)?
            } else {
                *offset
            };
            let skip = u64::from(f.be32(offset)?);
            return tiff(f, add(offset + 4, skip)?);
        }
    }
    Ok(Found::default())
}

fn iso6709(text: &str) -> Option<(f64, f64)> {
    let c = ISO6709.captures(text.trim())?;
    place(c[1].parse().ok(), c[2].parse().ok())
}

/// QuickTime `meta`: `keys` names the values in `ilst`
/// (`com.apple.quicktime.*`).
fn apple_keys(f: &Source, start: u64, stop: u64) -> Read<Found> {
    // An MP4 `meta` is a full box; QuickTime's is not.
    let start = if f.at(start + 4, 4)? != b"hdlr" {
        start + 4
    } else {
        start
    };
    let (mut names, mut values) = (Vec::<String>::new(), HashMap::<u64, Vec<u8>>::new());
    let mut level = Boxes::new(start, stop);
    while let Some((kind, box_start, box_stop)) = level.next(f)? {
        if &kind == b"keys" {
            let data = f.at(box_start, (box_stop - box_start).min(MAX_BOX_READ))?;
            let mut position = 8usize;
            let count = Order::Big.u32(data.get(4..8).ok_or(Damaged)?)? as usize;
            for _ in 0..count.min(MAX_ENTRIES) {
                let length = Order::Big.u32(data.get(position..).ok_or(Damaged)?)? as usize;
                if length < 8 {
                    break;
                }
                let end = (position + length).min(data.len());
                let name = data.get(position + 8..end).unwrap_or_default();
                names.push(String::from_utf8_lossy(name).into_owned());
                position += length;
            }
        } else if &kind == b"ilst" {
            let mut items = Boxes::new(box_start, box_stop);
            while let Some((index, item_start, item_stop)) = items.next(f)? {
                let mut inner = Boxes::new(item_start, item_stop);
                while let Some((what, data_start, data_stop)) = inner.next(f)? {
                    if &what == b"data" && data_stop - data_start <= 4096 {
                        let length = (data_stop - data_start).checked_sub(8).ok_or(Damaged)?;
                        values.insert(
                            u64::from(u32::from_be_bytes(index)),
                            f.at(data_start + 8, length)?,
                        );
                    }
                }
            }
        }
    }
    let named = |key: &str| -> String {
        names
            .iter()
            .position(|n| n == key)
            .and_then(|n| values.get(&(n as u64 + 1)))
            .map(|v| String::from_utf8_lossy(v).into_owned())
            .unwrap_or_default()
    };
    let mut found = Found {
        place: iso6709(&named("com.apple.quicktime.location.ISO6709")),
        ..Found::default()
    };
    let taken = date(&named("com.apple.quicktime.creationdate"));
    if !taken.is_empty() {
        found.taken = Some(taken);
    }
    let made = camera(
        &named("com.apple.quicktime.make"),
        &named("com.apple.quicktime.model"),
    );
    if !made.is_empty() {
        found.camera = Some(made);
    }
    Ok(found)
}

fn canon(f: &Source, start: u64, stop: u64) -> Read<Found> {
    let mut found = Found::default();
    // After the box's 16-byte UUID.
    let mut level = Boxes::new(start + 16, stop);
    while let Some((kind, box_start, _end)) = level.next(f)? {
        match &kind {
            b"CMT1" => {
                let first = tiff(f, box_start)?;
                found.camera.get_or_insert(first.camera.unwrap_or_default());
                found.taken.get_or_insert(first.taken.unwrap_or_default());
            }
            b"CMT2" => {
                let (order, entries) = tiff_start(f, box_start)?;
                let taken = exif_date(f, box_start, order, &entries)?;
                if !taken.is_empty() {
                    found.taken = Some(taken);
                } else {
                    found.taken.get_or_insert_with(String::new);
                }
            }
            b"CMT4" => {
                let (order, entries) = tiff_start(f, box_start)?;
                if let Some(at) = gps(f, box_start, order, &entries)? {
                    found.place = Some(at);
                }
            }
            _ => {}
        }
    }
    // Only what was found counts (the reference keeps truthy values).
    found.taken = found.taken.filter(|t| !t.is_empty());
    found.camera = found.camera.filter(|c| !c.is_empty());
    Ok(found)
}

fn created(seconds: u64) -> Read<String> {
    let unix = i64::try_from(seconds)
        .ok()
        .and_then(|s| s.checked_add(QUICKTIME_EPOCH))
        .ok_or(Damaged)?;
    // Past the reference's datetime range, the whole read fails there too.
    let moment = DateTime::from_timestamp(unix, 0)
        .filter(|m| m.year() <= 9999)
        .ok_or(Damaged)?;
    let this_year = Local::now().year();
    Ok(if (1990..=this_year + 1).contains(&moment.year()) {
        moment
            .with_timezone(&Local)
            .naive_local()
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string()
    } else {
        String::new()
    })
}

pub(super) fn movie(f: &Source, size: u64) -> Read<Found> {
    let Some((moov_start, moov_stop)) = Boxes::new(0, size).find(f, b"moov")? else {
        return Ok(Found::default());
    };
    let mut found = Found::default();
    let mut made = String::new();
    let mut level = Boxes::new(moov_start, moov_stop);
    while let Some((kind, start, stop)) = level.next(f)? {
        match &kind {
            b"mvhd" => {
                let head = f.at(start, 12)?;
                let seconds = if head[0] == 1 {
                    u64::from_be_bytes(head[4..12].try_into().map_err(|_| Damaged)?)
                } else {
                    u64::from(Order::Big.u32(&head[4..8])?)
                };
                if seconds != 0 {
                    made = created(seconds)?;
                }
            }
            b"udta" => {
                let mut inner = Boxes::new(start, stop);
                while let Some((what, inner_start, inner_stop)) = inner.next(f)? {
                    if &what == b"\xa9xyz" && inner_stop - inner_start <= 256 {
                        let length = (inner_stop - inner_start).checked_sub(4).ok_or(Damaged)?;
                        let raw = f.at(inner_start + 4, length)?;
                        let text: String = raw
                            .iter()
                            .filter(|b| b.is_ascii())
                            .map(|b| *b as char)
                            .collect();
                        if let Some(at) = iso6709(&text) {
                            found.place = Some(at);
                        }
                    }
                }
            }
            b"meta" => found.update(apple_keys(f, start, stop)?),
            b"uuid" => found.update(canon(f, start, stop)?),
            _ => {}
        }
    }
    found.taken.get_or_insert(made);
    Ok(found)
}
