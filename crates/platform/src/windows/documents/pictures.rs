//! Convert and edit pictures with Windows' own codecs.
//!
//! `convert` keeps what can be seen: it turns the pixels the way the picture is
//! meant to be shown, puts transparent parts on white where the new format has no
//! transparency, and leaves everything else behind. `edit` copies the picture in
//! its own format with its metadata, unless `strip` asks to remove them. A file
//! with several pictures, such as an animation, is refused instead of losing all
//! but the first.
use super::{LARGEST_PICTURE, document, pages, random_access, read, written};
use serde::{Deserialize, Serialize};
use std::io;
use windows::{
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapFrame, BitmapPixelFormat,
        BitmapRotation, BitmapTransform, ColorManagementMode, ExifOrientationMode,
    },
    Storage::Streams::{IRandomAccessStream, InMemoryRandomAccessStream},
    core::GUID,
};

/// The formats Windows can write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    Png,
    Jpeg,
    Bmp,
    Tiff,
    Gif,
    Ico,
    Pdf,
}
impl Format {
    /// The format with this file extension.
    pub fn named(extension: &str) -> Option<Self> {
        Some(match extension {
            "png" => Self::Png,
            "jpg" | "jpeg" => Self::Jpeg,
            "bmp" => Self::Bmp,
            "tif" | "tiff" => Self::Tiff,
            "gif" => Self::Gif,
            "ico" => Self::Ico,
            "pdf" => Self::Pdf,
            _ => return None,
        })
    }
}
/// What changes in a copy of a picture.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    /// `50%`, `1920x`, `x600`, or `800x600` for the largest size within it.
    pub resize: Option<String>,
    /// Turns to the right by 90 degrees, 0 to 3.
    pub turns: u8,
    /// Leave out what the picture does not show, such as place and camera.
    pub strip: bool,
}

/// Icons larger than this need more than one picture in the file.
const LARGEST_ICON: u32 = 256;
const BLUE_GREEN_RED_ALPHA: usize = 4;

struct Pixels {
    width: u32,
    height: u32,
    /// Dots per inch.
    density: (f64, f64),
    bytes: Vec<u8>,
}

fn decoder(stream: &IRandomAccessStream) -> io::Result<BitmapDecoder> {
    BitmapDecoder::CreateAsync(stream)
        .and_then(|decoder| decoder.join())
        .map_err(|e| {
            io::Error::other(format!(
                "Windows cannot read this picture ({}).",
                e.message().trim_end_matches(['.', ' '])
            ))
        })
}
/// The only picture in the file, or the largest one of an icon.
fn frame(decoder: &BitmapDecoder) -> io::Result<BitmapFrame> {
    let count = decoder.FrameCount()?;
    let frame = |i| -> io::Result<BitmapFrame> { Ok(decoder.GetFrameAsync(i)?.join()?) };
    if count == 1 {
        return frame(0);
    }
    if decoder.DecoderInformation()?.CodecId()? != BitmapDecoder::IcoDecoderId()? {
        return Err(io::Error::other(format!(
            "This file holds {count} pictures, for example an animation or several pages. All but one would be lost."
        )));
    }
    let mut best = frame(0)?;
    for i in 1..count {
        let next = frame(i)?;
        if next.PixelWidth()? > best.PixelWidth()? {
            best = next;
        }
    }
    Ok(best)
}
fn sized(width: u32, height: u32) -> io::Result<(u32, u32)> {
    if u64::from(width) * u64::from(height) > LARGEST_PICTURE {
        return Err(io::Error::other("The picture is too large."));
    }
    Ok((width, height))
}
/// The picture as it is meant to be shown, in the usual colors of screens.
fn pixels(stream: &IRandomAccessStream) -> io::Result<Pixels> {
    let frame = frame(&decoder(stream)?)?;
    let (width, height) = sized(frame.OrientedPixelWidth()?, frame.OrientedPixelHeight()?)?;
    let data = frame
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &BitmapTransform::new()?,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )?
        .join()?
        .DetachPixelData()?;
    if data.len() != width as usize * height as usize * BLUE_GREEN_RED_ALPHA {
        return Err(io::Error::other("The picture is damaged."));
    }
    let density = (frame.DpiX()?, frame.DpiY()?);
    Ok(Pixels {
        width,
        height,
        density: if density.0 > 1.0 && density.1 > 1.0 {
            density
        } else {
            (96.0, 96.0)
        },
        bytes: data.to_vec(),
    })
}
/// Put transparent parts on white, for formats without transparency.
fn on_white(bytes: &mut [u8]) {
    for pixel in bytes.as_chunks_mut::<BLUE_GREEN_RED_ALPHA>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 255 {
            continue;
        }
        for color in &mut pixel[..3] {
            *color = ((u32::from(*color) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        }
        pixel[3] = 255;
    }
}
fn encode(mut pixels: Pixels, encoder: GUID, change: &BitmapChange) -> io::Result<Vec<u8>> {
    let transparent = [
        BitmapEncoder::PngEncoderId()?,
        BitmapEncoder::TiffEncoderId()?,
        BitmapEncoder::GifEncoderId()?,
    ]
    .contains(&encoder);
    if !transparent {
        on_white(&mut pixels.bytes);
    }
    let out = InMemoryRandomAccessStream::new()?;
    let encoder = BitmapEncoder::CreateAsync(encoder, &out)?.join()?;
    encoder.SetPixelData(
        BitmapPixelFormat::Bgra8,
        if transparent {
            BitmapAlphaMode::Straight
        } else {
            BitmapAlphaMode::Ignore
        },
        pixels.width,
        pixels.height,
        pixels.density.0,
        pixels.density.1,
        &pixels.bytes,
    )?;
    change.apply(&encoder)?;
    encoder.FlushAsync()?.join()?;
    written(&out)
}

/// A new size, before the turns to the right.
#[derive(Default)]
struct BitmapChange {
    size: Option<(u32, u32)>,
    turns: u8,
}
impl BitmapChange {
    fn apply(&self, encoder: &BitmapEncoder) -> io::Result<()> {
        let transform = encoder.BitmapTransform()?;
        if let Some((width, height)) = self.size {
            transform.SetScaledWidth(width)?;
            transform.SetScaledHeight(height)?;
            transform
                .SetInterpolationMode(windows::Graphics::Imaging::BitmapInterpolationMode::Fant)?;
        }
        transform.SetRotation(match self.turns % 4 {
            1 => BitmapRotation::Clockwise90Degrees,
            2 => BitmapRotation::Clockwise180Degrees,
            3 => BitmapRotation::Clockwise270Degrees,
            _ => BitmapRotation::None,
        })?;
        Ok(())
    }
}
/// The size that `wanted` gives a picture of `width` and `height`.
fn resized(wanted: &str, width: u32, height: u32) -> io::Result<(u32, u32)> {
    let unclear = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "The size must look like 50%, 1920x, x600 or 800x600.",
        )
    };
    let number = |text: &str| {
        text.parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .map(f64::from)
            .ok_or_else(unclear)
    };
    let (w, h) = (f64::from(width), f64::from(height));
    let scale = if let Some(percent) = wanted.strip_suffix('%') {
        number(percent)? / 100.0
    } else {
        match wanted.split_once('x').ok_or_else(unclear)? {
            (x, "") => number(x)? / w,
            ("", y) => number(y)? / h,
            (x, y) => (number(x)? / w).min(number(y)? / h),
        }
    };
    let side = |length: f64| (length * scale).round().clamp(1.0, f64::from(u32::MAX)) as u32;
    sized(side(w), side(h))
}

pub(super) fn convert(file: &[u8], to: Format) -> io::Result<Vec<u8>> {
    let stream = if file.starts_with(b"%PDF-") {
        let count = document(file)?.PageCount()?;
        if count != 1 {
            return Err(io::Error::other(format!(
                "This PDF file has {count} pages. Save the wanted page as a PDF file of its own first."
            )));
        }
        read::page(file, 1)?
    } else {
        random_access(file)?
    };
    let pixels = pixels(&stream)?;
    let plain = BitmapChange::default();
    let id = match to {
        Format::Png => BitmapEncoder::PngEncoderId()?,
        Format::Jpeg => BitmapEncoder::JpegEncoderId()?,
        Format::Bmp => BitmapEncoder::BmpEncoderId()?,
        Format::Tiff => BitmapEncoder::TiffEncoderId()?,
        Format::Gif => BitmapEncoder::GifEncoderId()?,
        Format::Ico => return icon(pixels),
        Format::Pdf => {
            let (width, height, density) = (pixels.width, pixels.height, pixels.density);
            let photo = encode(pixels, BitmapEncoder::JpegEncoderId()?, &plain)?;
            return pages::of_photo(photo, width, height, density);
        }
    };
    encode(pixels, id, &plain)
}
/// An icon file with one PNG picture.
fn icon(pixels: Pixels) -> io::Result<Vec<u8>> {
    let longest = pixels.width.max(pixels.height);
    let (width, height) = if longest > LARGEST_ICON {
        resized(
            &format!("{LARGEST_ICON}x{LARGEST_ICON}"),
            pixels.width,
            pixels.height,
        )?
    } else {
        (pixels.width, pixels.height)
    };
    let change = BitmapChange {
        size: Some((width, height)),
        turns: 0,
    };
    let picture = encode(pixels, BitmapEncoder::PngEncoderId()?, &change)?;
    // Reserved, kind and count; then size (0 means 256), colors, planes, bits, length and place.
    let mut file = vec![
        0,
        0,
        1,
        0,
        1,
        0,
        width as u8,
        height as u8,
        0,
        0,
        1,
        0,
        32,
        0,
    ];
    file.extend((picture.len() as u32).to_le_bytes());
    file.extend(22u32.to_le_bytes());
    file.extend(picture);
    Ok(file)
}

pub(super) fn edit(file: &[u8], edit: &Edit) -> io::Result<Vec<u8>> {
    let source = random_access(file)?;
    let decoder = decoder(&source)?;
    let frame = frame(&decoder)?;
    let codec = decoder.DecoderInformation()?.CodecId()?;
    let encoder = [
        (BitmapDecoder::PngDecoderId()?, BitmapEncoder::PngEncoderId()?),
        (BitmapDecoder::JpegDecoderId()?, BitmapEncoder::JpegEncoderId()?),
        (BitmapDecoder::BmpDecoderId()?, BitmapEncoder::BmpEncoderId()?),
        (BitmapDecoder::TiffDecoderId()?, BitmapEncoder::TiffEncoderId()?),
        (BitmapDecoder::GifDecoderId()?, BitmapEncoder::GifEncoderId()?),
    ]
    .into_iter()
    .find_map(|(from, to)| (from == codec).then_some(to))
    .ok_or_else(|| {
        io::Error::other(
            "Windows can read this kind of picture, but not save it. Convert it to png or jpg first.",
        )
    })?;
    let (width, height) = (frame.OrientedPixelWidth()?, frame.OrientedPixelHeight()?);
    let size = edit
        .resize
        .as_deref()
        .map(|wanted| resized(wanted, width, height))
        .transpose()?;
    if edit.strip {
        let change = BitmapChange {
            size,
            turns: edit.turns,
        };
        return encode(pixels(&source)?, encoder, &change);
    }
    // The stored pixels may lie on their side, with a note how to show them. The
    // copy keeps both, so a size for the eye has to be turned for the pixels.
    let lying = (width, height) != (frame.PixelWidth()?, frame.PixelHeight()?);
    let change = BitmapChange {
        size: size.map(|(w, h)| if lying { (h, w) } else { (w, h) }),
        turns: edit.turns,
    };
    let out = InMemoryRandomAccessStream::new()?;
    let encoder = BitmapEncoder::CreateForTranscodingAsync(&out, &decoder)?.join()?;
    change.apply(&encoder)?;
    encoder.FlushAsync()?.join()?;
    written(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_the_shape() {
        let size = |wanted: &str| resized(wanted, 4000, 3000).ok();
        assert_eq!(size("50%"), Some((2000, 1500)));
        assert_eq!(size("1920x"), Some((1920, 1440)));
        assert_eq!(size("x600"), Some((800, 600)));
        assert_eq!(size("800x800"), Some((800, 600)));
        for wrong in ["", "x", "0x", "50", "-5%", "axb", "100000%", "1x2x3"] {
            assert_eq!(size(wrong), None, "{wrong}");
        }
        assert_eq!(resized("1x", 10, 100_000).ok(), Some((1, 10_000)));
        assert_eq!(resized("1%", 10, 10).ok(), Some((1, 1)));
    }

    #[test]
    fn transparent_parts_become_white() {
        let mut bytes = [0, 0, 0, 0, 0, 0, 0, 255, 0, 100, 200, 128];
        on_white(&mut bytes);
        assert_eq!(bytes[..8], [255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(bytes[8..], [127, 177, 227, 255]);
    }

    const RED: [u8; 4] = [0, 0, 255, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];

    /// 40 by 20 pixels: the left half red, the right half as given.
    fn halves(right: [u8; 4], encoder: GUID) -> Vec<u8> {
        super::super::prepare().unwrap();
        let row = [RED.repeat(20), right.repeat(20)].concat();
        let pixels = Pixels {
            width: 40,
            height: 20,
            density: (96.0, 96.0),
            bytes: row.repeat(20),
        };
        encode(pixels, encoder, &BitmapChange::default()).unwrap()
    }
    /// The size as shown, and the colors in the middle of the first and last
    /// quarter on the way from corner to corner.
    fn seen(file: &[u8]) -> (u32, u32, [u8; 4], [u8; 4]) {
        let p = pixels(&random_access(file).unwrap()).unwrap();
        let color = |part: u32| {
            let at = (p.height * part / 4 * p.width + p.width * part / 4) as usize * 4;
            p.bytes[at..at + 4].try_into().unwrap()
        };
        (p.width, p.height, color(1), color(3))
    }
    fn near(a: [u8; 4], b: [u8; 4]) -> bool {
        a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 12)
    }
    /// The same JPEG with a note that it lies on its side, and from which camera.
    fn lying(photo: &[u8]) -> Vec<u8> {
        let mut note = b"Exif\0\0MM\0*\0\0\0\x08\0\x02".to_vec();
        note.extend(b"\x01\x0f\0\x02\0\0\0\x07\0\0\0\x26");
        note.extend(b"\x01\x12\0\x03\0\0\0\x01\0\x06\0\0");
        note.extend(b"\0\0\0\0Camera\0\0");
        let length = (note.len() as u16 + 2).to_be_bytes();
        [&photo[..2], &[0xff, 0xe1], &length, &note, &photo[2..]].concat()
    }
    fn has(file: &[u8], word: &str) -> bool {
        file.windows(word.len()).any(|part| part == word.as_bytes())
    }

    #[test]
    fn every_format_shows_the_same_picture() {
        let png = halves([255, 0, 0, 0], BitmapEncoder::PngEncoderId().unwrap());
        for (to, start) in [
            (Format::Png, &b"\x89PNG"[..]),
            (Format::Jpeg, b"\xff\xd8"),
            (Format::Bmp, b"BM"),
            (Format::Tiff, b"II*"),
            (Format::Gif, b"GIF8"),
            (Format::Ico, b"\0\0\x01\0"),
        ] {
            let file = convert(&png, to).unwrap();
            assert!(file.starts_with(start), "{to:?} {:?}", &file[..4]);
            let (width, height, left, right) = seen(&file);
            println!("{to:?}: {width}x{height} {left:?} {right:?}");
            assert_eq!((width, height), (40, 20), "{to:?}");
            assert!(near(left, RED), "{to:?} {left:?}");
            // Transparent stays transparent, or becomes white.
            assert!(right[3] == 0 || near(right, [255; 4]), "{to:?} {right:?}");
            if matches!(to, Format::Png | Format::Ico) {
                assert_eq!(right[3], 0, "{to:?}");
            }
        }
        assert!(convert(b"words", Format::Png).is_err());
    }

    #[test]
    fn a_photo_that_lies_on_its_side_is_shown_upright() {
        let photo = lying(&halves(BLUE, BitmapEncoder::JpegEncoderId().unwrap()));
        let upright = |file: &[u8], size| {
            let (width, height, top, bottom) = seen(file);
            assert_eq!((width, height), size);
            assert!(near(top, RED) && near(bottom, BLUE), "{top:?} {bottom:?}");
        };
        upright(&photo, (20, 40));
        upright(&convert(&photo, Format::Png).unwrap(), (20, 40));
        let change = |resize: Option<&str>, turns, strip| {
            let resize = resize.map(str::to_owned);
            let change = Edit {
                resize,
                turns,
                strip,
            };
            edit(&photo, &change).unwrap()
        };
        let bare = change(None, 0, true);
        upright(&bare, (20, 40));
        assert!(has(&photo, "Camera") && !has(&bare, "Camera") && !has(&bare, "Exif"));
        for strip in [false, true] {
            let small = change(Some("10x"), 0, strip);
            upright(&small, (10, 20));
            assert_eq!(has(&small, "Camera"), !strip);
            // Upside down, blue is at the top.
            let (_, _, top, bottom) = seen(&change(None, 2, strip));
            assert!(near(top, BLUE) && near(bottom, RED), "{top:?} {bottom:?}");
            // To the right, what was at the top is at the right.
            let (width, height, left, right) = seen(&change(Some("50%"), 1, strip));
            assert_eq!((width, height), (20, 10));
            assert!(near(left, BLUE) && near(right, RED), "{left:?} {right:?}");
        }
    }

    #[test]
    fn a_copy_keeps_the_format_of_the_picture() {
        super::super::prepare().unwrap();
        let png = halves(BLUE, BitmapEncoder::PngEncoderId().unwrap());
        for format in [Format::Png, Format::Bmp, Format::Tiff, Format::Gif] {
            let file = convert(&png, format).unwrap();
            for strip in [false, true] {
                let change = Edit {
                    resize: Some("20x".into()),
                    turns: 2,
                    strip,
                };
                let copy = edit(&file, &change).unwrap();
                assert_eq!(copy[..2], file[..2], "{format:?}");
                let (width, height, left, right) = seen(&copy);
                assert_eq!((width, height), (20, 10), "{format:?}");
                assert!(
                    near(left, BLUE) && near(right, RED),
                    "{format:?} {strip} {left:?} {right:?}"
                );
            }
        }
    }

    #[test]
    fn nothing_is_lost_in_silence() {
        super::super::prepare().unwrap();
        let animation = include_bytes!("../../../tests/fixtures/animation.gif");
        let strip = Edit {
            strip: true,
            ..Edit::default()
        };
        for refused in [convert(animation, Format::Png), edit(animation, &strip)] {
            let refused = refused.unwrap_err().to_string();
            assert!(refused.contains("holds 2 pictures"), "{refused}");
        }
        // Windows reads WebP on ordinary computers, but writes it nowhere.
        let webp = include_bytes!("../../../tests/fixtures/red.webp");
        println!("webp: {:?}", convert(webp, Format::Png).map(|f| f.len()));
        println!("webp: {:?}", edit(webp, &strip).unwrap_err());
    }

    #[test]
    fn a_large_picture_fits_into_an_icon() {
        super::super::prepare().unwrap();
        let bytes = RED.repeat(600 * 300);
        let pixels = Pixels {
            width: 600,
            height: 300,
            density: (96.0, 96.0),
            bytes,
        };
        let file = icon(pixels).unwrap();
        assert_eq!(file[6..8], [0, 128]);
        assert_eq!(&seen(&file).2, &RED);
    }
}
