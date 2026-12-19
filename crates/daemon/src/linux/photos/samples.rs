//! Small photos, videos and GeoNames files built in memory for tests, ported
//! from the reference `tests/test_own_photo_search.py` builders.
//!
//! The unit tests of `details.rs`, `boxes.rs`, `places.rs` and `index.rs` and
//! the photo contract tests (`tests/contract/photos.rs`, through `#[path]`)
//! share these. Each builder returns the file's bytes: `tiff` an EXIF TIFF
//! structure with make, model, `DateTimeOriginal` and GPS; `jpeg`, `heic`,
//! `png` and `webp` wrap it as cameras do; `mp4` and `apple_mov` carry a
//! video's time, place and camera; `cities` zips `cities1000.txt` rows. It
//! depends only on `zip` and the standard library, so the contract test crate
//! can include it.
#![allow(dead_code)]

use std::io::Write;

pub struct Exif<'a> {
    pub big_endian: bool,
    pub make: &'a str,
    pub model: &'a str,
    pub taken: &'a str,
    pub gps: Option<(f64, f64)>,
}
impl Default for Exif<'_> {
    fn default() -> Self {
        Exif {
            big_endian: false,
            make: "Canon",
            model: "Canon EOS 80D",
            taken: "2023:07:04 15:20:11",
            gps: Some((48.8566, 2.3522)),
        }
    }
}
type Field = (u16, u16, u32, Vec<u8>);

fn u16b(v: u16, big: bool) -> [u8; 2] {
    if big {
        v.to_be_bytes()
    } else {
        v.to_le_bytes()
    }
}
fn u32b(v: u32, big: bool) -> [u8; 4] {
    if big {
        v.to_be_bytes()
    } else {
        v.to_le_bytes()
    }
}
fn ifd(mut entries: Vec<Field>, start: u32, big: bool) -> Vec<u8> {
    entries.sort_by_key(|e| e.0);
    let mut table = u16b(entries.len() as u16, big).to_vec();
    let mut extra = Vec::new();
    let data_at = start + 2 + 12 * entries.len() as u32 + 4;
    for (tag, kind, count, data) in entries {
        table.extend(u16b(tag, big));
        table.extend(u16b(kind, big));
        table.extend(u32b(count, big));
        if data.len() <= 4 {
            let mut inline = data.clone();
            inline.resize(4, 0);
            table.extend(inline);
        } else {
            table.extend(u32b(data_at + extra.len() as u32, big));
            extra.extend(data);
        }
    }
    table.extend(u32b(0, big));
    table.extend(extra);
    table
}
fn ascii(text: &str) -> (u16, u32, Vec<u8>) {
    let mut raw = text.as_bytes().to_vec();
    raw.push(0);
    (2, raw.len() as u32, raw)
}
fn degrees(value: f64, big: bool) -> (u16, u32, Vec<u8>) {
    let whole = value.trunc() as u32;
    let minutes = ((value - value.trunc()) * 60.).trunc() as u32;
    let seconds =
        (((value - f64::from(whole)) * 60. - f64::from(minutes)) * 60. * 1000.).round() as u32;
    let raw = [whole, 1, minutes, 1, seconds, 1000]
        .iter()
        .flat_map(|v| u32b(*v, big))
        .collect();
    (5, 3, raw)
}
fn field(tag: u16, (kind, count, data): (u16, u32, Vec<u8>)) -> Field {
    (tag, kind, count, data)
}
pub fn tiff(e: &Exif) -> Vec<u8> {
    let big = e.big_endian;
    let exif: Vec<Field> = if e.taken.is_empty() {
        vec![]
    } else {
        vec![field(0x9003, ascii(e.taken))]
    };
    let located: Vec<Field> = e.gps.map_or_else(Vec::new, |(lat, lon)| {
        vec![
            field(1, ascii(if lat >= 0. { "N" } else { "S" })),
            field(2, degrees(lat.abs(), big)),
            field(3, ascii(if lon >= 0. { "E" } else { "W" })),
            field(4, degrees(lon.abs(), big)),
        ]
    });
    let directory = |exif_at: u32, gps_at: u32| {
        let mut entries = vec![field(0x010F, ascii(e.make)), field(0x0110, ascii(e.model))];
        if !exif.is_empty() {
            entries.push((0x8769, 4, 1, u32b(exif_at, big).to_vec()));
        }
        if !located.is_empty() {
            entries.push((0x8825, 4, 1, u32b(gps_at, big).to_vec()));
        }
        ifd(entries, 8, big)
    };
    let exif_at = 8 + directory(0, 0).len() as u32;
    let exif_bytes = if exif.is_empty() {
        vec![]
    } else {
        ifd(exif.clone(), exif_at, big)
    };
    let gps_at = exif_at + exif_bytes.len() as u32;
    let gps_bytes = if located.is_empty() {
        vec![]
    } else {
        ifd(located.clone(), gps_at, big)
    };
    let mut out = if big { b"MM".to_vec() } else { b"II".to_vec() };
    out.extend(u16b(42, big));
    out.extend(u32b(8, big));
    out.extend(directory(exif_at, gps_at));
    out.extend(exif_bytes);
    out.extend(gps_bytes);
    out
}
pub fn jpeg(e: &Exif) -> Vec<u8> {
    let mut exif = b"Exif\0\0".to_vec();
    exif.extend(tiff(e));
    let jfif = b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0";
    let mut out = b"\xff\xd8\xff\xe0".to_vec();
    out.extend((2 + jfif.len() as u16).to_be_bytes());
    out.extend(jfif);
    out.extend(b"\xff\xe1");
    out.extend((2 + exif.len() as u16).to_be_bytes());
    out.extend(exif);
    out.extend(b"\xff\xda\0\x02");
    out.extend([0; 32]);
    out.extend(b"\xff\xd9");
    out
}
pub fn r#box(kind: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = (8 + payload.len() as u32).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(payload);
    out
}
pub fn heic(e: &Exif) -> Vec<u8> {
    let mut exif = 0u32.to_be_bytes().to_vec();
    exif.extend(tiff(e));
    let ftyp = r#box(b"ftyp", b"heic\0\0\0\0mif1heic");
    let meta = |offset: u32| {
        let mut infe = vec![2, 0, 0, 0, 0, 1, 0, 0];
        infe.extend(b"Exif\0");
        let infe = r#box(b"infe", &infe);
        let mut iinf = b"\0\0\0\0\0\x01".to_vec();
        iinf.extend(infe);
        let mut iloc = b"\0\0\0\0\x44\x00".to_vec();
        for half in [1u16, 1, 0, 1] {
            iloc.extend(half.to_be_bytes());
        }
        iloc.extend(offset.to_be_bytes());
        iloc.extend((exif.len() as u32).to_be_bytes());
        let mut hdlr = vec![0; 8];
        hdlr.extend(b"pict");
        hdlr.extend([0; 13]);
        let mut body = b"\0\0\0\0".to_vec();
        body.extend(r#box(b"hdlr", &hdlr));
        body.extend(r#box(b"iinf", &iinf));
        body.extend(r#box(b"iloc", &iloc));
        r#box(b"meta", &body)
    };
    let offset = (ftyp.len() + meta(0).len() + 8) as u32;
    let mut out = ftyp;
    out.extend(meta(offset));
    out.extend(r#box(b"mdat", &exif));
    out
}
/// An MP4 made at `unix` seconds (UTC) with an Android `©xyz` place.
pub fn mp4(unix: i64, iso6709: &str) -> Vec<u8> {
    let mut mvhd = b"\0\0\0\0".to_vec();
    mvhd.extend(((unix + 2_082_844_800) as u32).to_be_bytes());
    mvhd.extend([0; 4]);
    mvhd.extend([0; 88]);
    let mut place = (iso6709.len() as u16).to_be_bytes().to_vec();
    place.extend(0x15C7u16.to_be_bytes());
    place.extend(iso6709.as_bytes());
    let mut moov = r#box(b"mvhd", &mvhd);
    moov.extend(r#box(b"udta", &r#box(b"\xa9xyz", &place)));
    let mut out = r#box(b"ftyp", b"isom\0\0\x02\0isomiso2");
    out.extend(r#box(b"moov", &moov));
    out
}
pub fn apple_mov() -> Vec<u8> {
    let names: [&[u8]; 4] = [
        b"com.apple.quicktime.location.ISO6709",
        b"com.apple.quicktime.creationdate",
        b"com.apple.quicktime.make",
        b"com.apple.quicktime.model",
    ];
    let values: [&[u8]; 4] = [
        b"+36.6002-121.8947+010.000/",
        b"2025-12-24T18:30:05-0800",
        b"Apple",
        b"iPhone 15",
    ];
    let mut keys = b"\0\0\0\0".to_vec();
    keys.extend((names.len() as u32).to_be_bytes());
    for n in names {
        keys.extend((8 + n.len() as u32).to_be_bytes());
        keys.extend(b"mdta");
        keys.extend(n);
    }
    let mut ilst = Vec::new();
    for (n, value) in values.iter().enumerate() {
        let mut data = b"\0\0\0\x01\0\0\0\0".to_vec();
        data.extend(*value);
        ilst.extend(r#box(&(n as u32 + 1).to_be_bytes(), &r#box(b"data", &data)));
    }
    let mut hdlr = vec![0; 8];
    hdlr.extend(b"mdta");
    hdlr.extend([0; 13]);
    let mut meta = r#box(b"hdlr", &hdlr);
    meta.extend(r#box(b"keys", &keys));
    meta.extend(r#box(b"ilst", &ilst));
    let mut moov = r#box(b"mvhd", &[0; 100]);
    moov.extend(r#box(b"meta", &meta));
    let mut out = r#box(b"ftyp", b"qt  \0\0\0\0qt  ");
    out.extend(r#box(b"moov", &moov));
    out
}
pub fn png() -> Vec<u8> {
    let exif = tiff(&Exif {
        make: "",
        model: "",
        gps: None,
        taken: "2021:02:03 04:05:06",
        ..Exif::default()
    });
    let chunk = |kind: &[u8], data: &[u8]| {
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend(kind);
        c.extend(data);
        c.extend([0; 4]);
        c
    };
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &[0; 13]));
    out.extend(chunk(b"eXIf", &exif));
    out.extend(chunk(b"IEND", b""));
    out
}
pub fn webp() -> Vec<u8> {
    let mut exif = b"Exif\0\0".to_vec();
    exif.extend(tiff(&Exif {
        make: "Google",
        model: "Pixel 8",
        gps: None,
        ..Exif::default()
    }));
    let mut body = b"WEBPVP8X".to_vec();
    body.extend(10u32.to_le_bytes());
    body.extend([0; 10]);
    body.extend(b"EXIF");
    body.extend((exif.len() as u32).to_le_bytes());
    let odd = exif.len() & 1;
    body.extend(exif);
    body.extend(vec![0; odd]);
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}
/// `cities1000.zip` holding one GeoNames row per `(name, lat, lon, country,
/// region code)`.
pub fn cities(rows: &[(&str, f64, f64, &str, &str)]) -> Vec<u8> {
    let mut text = String::new();
    for (name, lat, lon, country, admin1) in rows {
        let fields = [
            "1",
            name,
            name,
            "",
            &lat.to_string(),
            &lon.to_string(),
            "P",
            "PPL",
            country,
            "",
            admin1,
            "",
            "",
            "",
            "5000",
            "",
            "10",
            "Europe/Paris",
            "2024-01-01",
        ];
        text.push_str(&fields.join("\t"));
        text.push('\n');
    }
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    zip.start_file("cities1000.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(text.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}
