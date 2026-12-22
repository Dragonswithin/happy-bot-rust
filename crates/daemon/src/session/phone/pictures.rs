//! Pictures that a phone may fetch: exactly those that a card or a conversation showed it.
//!
//! Cards name pictures by their path on this computer. Before a card goes to a phone,
//! `replace` puts a reference in place of each path and remembers what it stands for.
//! `read` accepts only such a reference, for the phone that got it, so the call cannot
//! be used to read other files. A reference stays the same while the file does, which
//! lets the phone keep the picture. After a restart it works again once the phone has
//! loaded the conversation. The list is in memory and bounded.
use super::super::{
    api::{self, Fault, Result},
    store,
};
use image::ImageReader;
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    io::Cursor,
    path::PathBuf,
    sync::Mutex,
};

const MAX_REFERENCES: usize = 4000;
const MAX_BYTES: u64 = 48 * 1024 * 1024;
/// The longest side of a small picture, in pixels.
const SMALL: u32 = 640;

#[derive(Default)]
struct Issued {
    paths: BTreeMap<String, PathBuf>,
    order: VecDeque<String>,
}
static ISSUED: Mutex<Option<Issued>> = Mutex::new(None);

fn local(value: &str) -> Option<PathBuf> {
    if value.starts_with('/') {
        return Some(value.into());
    }
    url::Url::parse(value)
        .ok()
        .filter(|u| u.scheme() == "file")
        .and_then(|u| u.to_file_path().ok())
}
/// A reference for this phone to one local file, or nothing when it cannot be read.
pub(super) fn issue(path: &std::path::Path, phone: &str) -> Option<String> {
    let info = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let changed = info
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    let name = format!("{phone}\n{}\n{changed}\n{}", path.display(), info.len());
    let reference = store::hash(name.as_bytes())[..32].to_owned();
    let key = format!("{phone}/{reference}");
    let mut held = ISSUED.lock().unwrap_or_else(|e| e.into_inner());
    let issued = held.get_or_insert_default();
    if issued.paths.insert(key.clone(), path.to_owned()).is_none() {
        issued.order.push_back(key);
        while issued.order.len() > MAX_REFERENCES {
            if let Some(old) = issued.order.pop_front() {
                issued.paths.remove(&old);
            }
        }
    }
    Some(reference)
}
/// Puts references in place of the paths in a card.
pub(super) fn replace(card: &mut Value, phone: &str) {
    let (list, field) = match card["kind"].as_str() {
        Some("pictures") => ("pictures", "file"),
        Some("photos") => ("photos", "thumbnail"),
        Some("wallpapers") => ("wallpapers", "preview"),
        _ => return,
    };
    for item in card[list].as_array_mut().into_iter().flatten() {
        let Some(path) = item[field].as_str().and_then(local) else {
            continue;
        };
        if let Some(fields) = item.as_object_mut() {
            fields.remove(field);
            if let Some(reference) = issue(&path, phone) {
                fields.insert("picture".into(), reference.into());
            }
        }
    }
}
/// The bytes of an issued picture and their type. A small one is a JPEG.
pub(super) async fn read(
    phone: &str,
    reference: &str,
    small: bool,
) -> Result<(Vec<u8>, &'static str)> {
    let missing = || Fault::missing("That picture is no longer available.");
    let path = ISSUED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|i| i.paths.get(&format!("{phone}/{reference}")).cloned())
        .ok_or_else(missing)?;
    api::blocking(move || {
        let size = std::fs::metadata(&path).map_err(|_| missing())?.len();
        if size > MAX_BYTES {
            return Err(Fault::invalid("That picture is too large to send."));
        }
        let data = std::fs::read(&path).map_err(|_| missing())?;
        let kind = kind(&data).ok_or_else(|| Fault::invalid("That file is not a picture."))?;
        if small && let Some(reduced) = shrink(&data) {
            return Ok((reduced, "image/jpeg"));
        }
        Ok((data, kind))
    })
    .await
}
pub(super) fn kind(data: &[u8]) -> Option<&'static str> {
    Some(match data {
        [0x89, b'P', b'N', b'G', ..] => "image/png",
        [0xff, 0xd8, 0xff, ..] => "image/jpeg",
        [b'G', b'I', b'F', b'8', ..] => "image/gif",
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => "image/webp",
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', ..] => "image/avif",
        [_, _, _, _, b'f', b't', b'y', b'p', b'h', b'e', ..] => "image/heic",
        _ => return None,
    })
}
/// A JPEG that fits a phone's list, or nothing when the format is not known here.
pub(super) fn shrink(data: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(400 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turned = image::ImageDecoder::orientation(&mut decoder).ok()?;
    let mut picture = image::DynamicImage::from_decoder(decoder).ok()?;
    if picture.width().max(picture.height()) > SMALL {
        picture = picture.thumbnail(SMALL, SMALL);
    }
    picture.apply_orientation(turned);
    let mut out = Cursor::new(vec![]);
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
    picture.to_rgb8().write_with_encoder(encoder).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn only_shown_pictures_can_be_read_and_only_by_their_phone() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("made.png");
        let mut png = Cursor::new(vec![]);
        image::RgbImage::from_pixel(1200, 800, image::Rgb([9, 90, 200]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(&file, png.into_inner()).unwrap();
        let mut card = json!({"kind":"pictures","pictures":[{"id":"1","file":file,"prompt":"Sea"},{"id":"2","file":"/nowhere.png"}]});
        replace(&mut card, "phone");
        assert!(!card.to_string().contains("made.png"));
        assert!(card["pictures"][1]["picture"].is_null());
        let reference = card["pictures"][0]["picture"].as_str().unwrap();
        let (_, kind) = read("phone", reference, false).await.unwrap();
        assert_eq!(kind, "image/png");
        let (small, kind) = read("phone", reference, true).await.unwrap();
        assert_eq!(kind, "image/jpeg");
        assert_eq!(image::load_from_memory(&small).unwrap().width(), SMALL);
        assert!(read("other", reference, false).await.is_err());
        assert!(read("phone", "0123", false).await.is_err());
    }

    #[test]
    fn web_thumbnails_and_other_cards_stay_as_they_are() {
        for card in [
            json!({"kind":"photos","photos":[{"thumbnail":"data:image/jpeg;base64,AA=="}]}),
            json!({"kind":"weather","place":"Here"}),
        ] {
            let mut sent = card.clone();
            replace(&mut sent, "phone");
            assert_eq!(sent, card);
        }
    }
}
