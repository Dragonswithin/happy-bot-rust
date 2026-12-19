//! Minimal PNG reading and writing for Help screenshot edits (crop, mark a
//! point), using only the zlib and CRC support already provided by `flate2`.
//!
//! `decode` accepts the non-interlaced 8-bit greyscale, RGB, greyscale-alpha
//! and RGBA images that screenshot tools write, checks every chunk's CRC and
//! bounds the decompressed size before allocating. Other layouts return
//! `None`, which the caller reports as an edit failure. `encode` writes RGB or
//! RGBA with only the critical chunks, so metadata from the original capture
//! (text chunks, timestamps) never reaches the edited copy. All work is
//! CPU-bound on the caller's thread; callers use a blocking worker.
use flate2::{Compression, Crc, read::ZlibDecoder, write::ZlibEncoder};
use std::io::{Read, Write};

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAX_PIXELS: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Image {
    pub width: u32,
    pub height: u32,
    /// 3 (RGB) or 4 (RGBA) bytes per pixel, row-major without padding.
    pub channels: usize,
    pub pixels: Vec<u8>,
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = (
        (p - i16::from(a)).abs(),
        (p - i16::from(b)).abs(),
        (p - i16::from(c)).abs(),
    );
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

pub(super) fn decode(data: &[u8]) -> Option<Image> {
    let mut rest = data.strip_prefix(SIGNATURE)?;
    let (mut header, mut compressed) = (None, Vec::new());
    loop {
        let length = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        let kind = rest.get(4..8)?;
        let body = rest.get(8..8 + length)?;
        let stored = u32::from_be_bytes(rest.get(8 + length..12 + length)?.try_into().ok()?);
        let mut crc = Crc::new();
        crc.update(kind);
        crc.update(body);
        if crc.sum() != stored {
            return None;
        }
        match kind {
            b"IHDR" if body.len() == 13 => header = Some(body.to_vec()),
            b"IDAT" => compressed.extend_from_slice(body),
            b"IEND" => break,
            _ if kind[0].is_ascii_uppercase() => return None, // Unknown critical chunk.
            _ => {}
        }
        rest = &rest[12 + length..];
    }
    let h = header?;
    let width = u32::from_be_bytes(h[0..4].try_into().ok()?);
    let height = u32::from_be_bytes(h[4..8].try_into().ok()?);
    let (depth, color, interlace) = (h[8], h[9], h[12]);
    let source_channels = match color {
        0 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    if depth != 8
        || interlace != 0
        || width == 0
        || height == 0
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return None;
    }
    let stride = width as usize * source_channels;
    let expected = (stride + 1) * height as usize;
    let mut raw = Vec::with_capacity(expected);
    ZlibDecoder::new(compressed.as_slice())
        .take(expected as u64 + 1)
        .read_to_end(&mut raw)
        .ok()?;
    if raw.len() != expected {
        return None;
    }
    let mut plain = vec![0u8; stride * height as usize];
    for y in 0..height as usize {
        let filter = raw[y * (stride + 1)];
        let line = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
        let (done, current) = plain.split_at_mut(y * stride);
        let previous = (y > 0).then(|| &done[(y - 1) * stride..]);
        let current = &mut current[..stride];
        for x in 0..stride {
            let a = if x >= source_channels {
                current[x - source_channels]
            } else {
                0
            };
            let b = previous.map_or(0, |p| p[x]);
            let c = match previous {
                Some(p) if x >= source_channels => p[x - source_channels],
                _ => 0,
            };
            current[x] = line[x].wrapping_add(match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return None,
            });
        }
    }
    let channels = if source_channels % 2 == 0 { 4 } else { 3 };
    let pixels = match source_channels {
        1 => plain.iter().flat_map(|&g| [g, g, g]).collect(),
        2 => plain
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        _ => plain,
    };
    Some(Image {
        width,
        height,
        channels,
        pixels,
    })
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    let mut crc = Crc::new();
    crc.update(kind);
    crc.update(body);
    out.extend_from_slice(&crc.sum().to_be_bytes());
}
pub(super) fn encode(image: &Image) -> Vec<u8> {
    let stride = image.width as usize * image.channels;
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    for (y, row) in image.pixels.chunks_exact(stride).enumerate() {
        // The Up filter compresses screenshots' flat areas well.
        let line: Vec<u8> = if y == 0 {
            std::iter::once(0).chain(row.iter().copied()).collect()
        } else {
            let above = &image.pixels[(y - 1) * stride..y * stride];
            std::iter::once(2)
                .chain(row.iter().zip(above).map(|(v, u)| v.wrapping_sub(*u)))
                .collect()
        };
        encoder.write_all(&line).expect("in-memory compression");
    }
    let compressed = encoder.finish().expect("in-memory compression");
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&image.width.to_be_bytes());
    header.extend_from_slice(&image.height.to_be_bytes());
    header.extend_from_slice(&[8, if image.channels == 4 { 6 } else { 2 }, 0, 0, 0]);
    let mut out = SIGNATURE.to_vec();
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &compressed);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Keep the rectangle `[x0, x1) × [y0, y1)`, clamped to the image.
pub(super) fn crop(image: &Image, x0: u32, y0: u32, x1: u32, y1: u32) -> Image {
    let (x1, y1) = (x1.min(image.width), y1.min(image.height));
    let (x0, y0) = (x0.min(x1.saturating_sub(1)), y0.min(y1.saturating_sub(1)));
    let stride = image.width as usize * image.channels;
    let mut pixels = Vec::new();
    for y in y0..y1 {
        let start = y as usize * stride + x0 as usize * image.channels;
        pixels.extend_from_slice(&image.pixels[start..start + (x1 - x0) as usize * image.channels]);
    }
    Image {
        width: x1 - x0,
        height: y1 - y0,
        channels: image.channels,
        pixels,
    }
}
/// Draw a ring of `width` pixels whose outer radius is `radius` around
/// `(cx, cy)` on an RGB image.
pub(super) fn ring(image: &mut Image, cx: i64, cy: i64, radius: i64, width: i64, color: [u8; 3]) {
    let outer = (radius as f64 + 0.5).powi(2);
    let inner = ((radius - width) as f64 + 0.5).max(0.).powi(2);
    for y in (cy - radius).max(0)..=(cy + radius).min(i64::from(image.height) - 1) {
        for x in (cx - radius).max(0)..=(cx + radius).min(i64::from(image.width) - 1) {
            let d = ((x - cx).pow(2) + (y - cy).pow(2)) as f64;
            if d <= outer && d > inner {
                let at = (y as usize * image.width as usize + x as usize) * image.channels;
                image.pixels[at..at + 3].copy_from_slice(&color);
            }
        }
    }
}
/// Drop the alpha channel, as Pillow's `convert("RGB")` does.
pub(super) fn opaque(image: Image) -> Image {
    if image.channels == 3 {
        return image;
    }
    Image {
        pixels: image
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect(),
        channels: 3,
        ..image
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Image {
        let (width, height) = (5u32, 4u32);
        let pixels = (0..width * height)
            .flat_map(|i| [i as u8 * 10, 255 - i as u8, (i * 7) as u8, 200])
            .collect();
        Image {
            width,
            height,
            channels: 4,
            pixels,
        }
    }
    #[test]
    fn round_trip_and_reject_corruption() {
        let image = sample();
        let bytes = encode(&image);
        assert_eq!(decode(&bytes), Some(image.clone()));
        let mut broken = bytes.clone();
        let last = broken.len() - 20;
        broken[last] ^= 1;
        assert_eq!(decode(&broken), None);
        assert_eq!(decode(b"not a png"), None);
        let rgb = opaque(image);
        assert_eq!(decode(&encode(&rgb)), Some(rgb));
    }
    #[test]
    fn reads_every_filter_type() {
        // A 3x2 RGB image whose rows use filters Sub, then Paeth, compressed by hand.
        let raw = [
            1u8, 10, 20, 30, 1, 1, 1, 2, 2, 2, 4, 5, 5, 5, 0, 0, 0, 1, 1, 1,
        ];
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        z.write_all(&raw).unwrap();
        let mut file = SIGNATURE.to_vec();
        chunk(&mut file, b"IHDR", &[0, 0, 0, 3, 0, 0, 0, 2, 8, 2, 0, 0, 0]);
        chunk(&mut file, b"tEXt", b"Comment\0kept out");
        chunk(&mut file, b"IDAT", &z.finish().unwrap());
        chunk(&mut file, b"IEND", &[]);
        let image = decode(&file).unwrap();
        assert_eq!(&image.pixels[..9], &[10, 20, 30, 11, 21, 31, 13, 23, 33]);
        assert_eq!(&image.pixels[9..12], &[15, 25, 35]);
        assert_eq!(&image.pixels[12..18], &[15, 25, 35, 16, 26, 36]);
        assert!(!encode(&image).windows(4).any(|w| w == b"tEXt"));
    }
    #[test]
    fn crop_and_mark() {
        let image = opaque(sample());
        let part = crop(&image, 1, 1, 3, 4);
        assert_eq!((part.width, part.height), (2, 3));
        assert_eq!(&part.pixels[..3], &image.pixels[18..21]);
        let mut canvas = Image {
            width: 21,
            height: 21,
            channels: 3,
            pixels: vec![0; 21 * 21 * 3],
        };
        ring(&mut canvas, 10, 10, 8, 2, [255, 0, 0]);
        let at = |x: usize, y: usize| canvas.pixels[(y * 21 + x) * 3];
        assert_eq!(at(10, 2), 255);
        assert_eq!(at(10, 10), 0);
        assert_eq!(at(0, 0), 0);
    }
}
