//! Make PDF files from pages of others, or from a photo.
//!
//! Windows reads PDF files but writes none, so `lopdf` does this. `join` copies
//! each page with everything it needs: fonts, pictures, notes and links. Links to
//! a page that is not taken along lead nowhere. What belongs to a whole document,
//! such as its table of contents, title and form scripts, is left behind.
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, path::PathBuf};

/// Pages of a PDF file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pages {
    pub source: PathBuf,
    /// Counted from 1, in the wanted order. All of them if this is missing.
    pub numbers: Option<Vec<u32>>,
}

/// A page may leave these to the groups of pages above it.
const INHERITED: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
/// Groups of pages above one another, against a file that never ends.
const DEEPEST: usize = 64;
/// The longer side of an A4 page, in points of 1/72 inch.
const LONGEST_SIDE: f64 = 842.0;

/// Where the objects of a source are in the new file. Pages that stay behind have
/// no place.
type Places = BTreeMap<ObjectId, Option<ObjectId>>;

fn failed(e: lopdf::Error) -> io::Error {
    io::Error::other(format!("The PDF file could not be made ({e})."))
}
pub(super) fn join(parts: &[Pages]) -> io::Result<Vec<u8>> {
    let mut book = Book::new();
    for part in parts {
        let name = part.source.file_name().unwrap_or_default();
        let name = name.to_string_lossy();
        let source = Document::load_mem(&super::file(&part.source)?)
            .map_err(|_| io::Error::other(format!("{name} is not a readable PDF file.")))?;
        if source.is_encrypted() || source.trailer.has(b"Encrypt") {
            return Err(io::Error::other(format!(
                "{name} is protected with a password."
            )));
        }
        book.take(&source, part.numbers.as_deref(), &name)?;
    }
    book.finish()
}
/// A PDF file with one page that shows this JPEG picture, no larger than A4.
pub(super) fn of_photo(
    photo: Vec<u8>,
    width: u32,
    height: u32,
    density: (f64, f64),
) -> io::Result<Vec<u8>> {
    let (w, h) = (
        f64::from(width) * 72.0 / density.0,
        f64::from(height) * 72.0 / density.1,
    );
    let scale = (LONGEST_SIDE / w.max(h)).min(1.0);
    let (w, h) = ((w * scale) as f32, (h * scale) as f32);
    let mut book = Book::new();
    let picture = book.made.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "ColorSpace" => "DeviceRGB",
            "Width" => i64::from(width), "Height" => i64::from(height),
            "BitsPerComponent" => 8, "Filter" => "DCTDecode",
        },
        photo,
    ));
    let drawing = format!("q {w} 0 0 {h} 0 0 cm /Photo Do Q");
    let drawing = book
        .made
        .add_object(Stream::new(dictionary! {}, drawing.into_bytes()));
    let page = book.made.add_object(dictionary! {
        "Type" => "Page", "Parent" => book.pages, "Contents" => drawing,
        "MediaBox" => vec![0.into(), 0.into(), w.into(), h.into()],
        "Resources" => dictionary! { "XObject" => dictionary! { "Photo" => picture } },
    });
    book.order.push(page.into());
    book.finish()
}

/// The new file.
struct Book {
    made: Document,
    pages: ObjectId,
    order: Vec<Object>,
}
impl Book {
    fn new() -> Self {
        let mut made = Document::with_version("1.7");
        let pages = made.new_object_id();
        Self {
            made,
            pages,
            order: Vec::new(),
        }
    }
    fn take(&mut self, source: &Document, numbers: Option<&[u32]>, name: &str) -> io::Result<()> {
        let all = source.get_pages();
        let wanted: Vec<ObjectId> = match numbers {
            None => all.values().copied().collect(),
            Some(numbers) => numbers
                .iter()
                .map(|n| {
                    all.get(n).copied().ok_or_else(|| {
                        io::Error::other(format!(
                            "{name} has {} pages, so there is no page {n}.",
                            all.len()
                        ))
                    })
                })
                .collect::<io::Result<_>>()?,
        };
        if wanted.is_empty() {
            return Err(io::Error::other(format!("{name} has no pages.")));
        }
        let mut places: Places = all.values().map(|id| (*id, None)).collect();
        let new: Vec<ObjectId> = wanted
            .iter()
            .map(|id| {
                let new = self.made.new_object_id();
                places.insert(*id, Some(new));
                new
            })
            .collect();
        for (id, new) in wanted.into_iter().zip(new) {
            let mut page = page(source, id).map_err(failed)?;
            let mut left = Vec::new();
            self.dictionary(&mut page, &mut places, &mut left);
            page.set("Parent", self.pages);
            self.made.objects.insert(new, page.into());
            while let Some((old, new)) = left.pop() {
                let mut object = source.get_object(old).cloned().unwrap_or(Object::Null);
                self.object(&mut object, &mut places, &mut left);
                self.made.objects.insert(new, object);
            }
            self.order.push(new.into());
        }
        Ok(())
    }
    /// Let what `object` refers to point into the new file. Adds what still has to
    /// be copied to `left`.
    fn object(
        &mut self,
        object: &mut Object,
        places: &mut Places,
        left: &mut Vec<(ObjectId, ObjectId)>,
    ) {
        match object {
            Object::Reference(id) => {
                let place = *places.entry(*id).or_insert_with(|| {
                    let new = self.made.new_object_id();
                    left.push((*id, new));
                    Some(new)
                });
                *object = place.map_or(Object::Null, Object::Reference);
            }
            Object::Array(items) => {
                for item in items {
                    self.object(item, places, left);
                }
            }
            Object::Dictionary(entries) => self.dictionary(entries, places, left),
            Object::Stream(stream) => self.dictionary(&mut stream.dict, places, left),
            _ => {}
        }
    }
    fn dictionary(
        &mut self,
        entries: &mut Dictionary,
        places: &mut Places,
        left: &mut Vec<(ObjectId, ObjectId)>,
    ) {
        for (_, value) in entries.iter_mut() {
            self.object(value, places, left);
        }
    }
    fn finish(mut self) -> io::Result<Vec<u8>> {
        let count = self.order.len() as i64;
        self.made.objects.insert(
            self.pages,
            dictionary! { "Type" => "Pages", "Kids" => self.order, "Count" => count }.into(),
        );
        let catalog = self
            .made
            .add_object(dictionary! { "Type" => "Catalog", "Pages" => self.pages });
        self.made.trailer.set("Root", catalog);
        let mut bytes = Vec::new();
        self.made
            .save_to(&mut bytes)
            .map_err(|e| io::Error::other(format!("The PDF file could not be made ({e}).")))?;
        Ok(bytes)
    }
}
/// A page that needs none of the groups above it.
fn page(source: &Document, id: ObjectId) -> lopdf::Result<Dictionary> {
    let mut page = source.get_dictionary(id)?.clone();
    let parent = |entries: &Dictionary| entries.get(b"Parent").and_then(Object::as_reference).ok();
    let mut above = parent(&page);
    for _ in 0..DEEPEST {
        let Some(group) = above.and_then(|id| source.get_dictionary(id).ok()) else {
            break;
        };
        for name in INHERITED {
            if let (false, Ok(value)) = (page.has(name), group.get(name)) {
                page.set(name, value.clone());
            }
        }
        above = parent(group);
    }
    // These lead to the whole document.
    for name in [&b"Parent"[..], b"B", b"StructParents"] {
        page.remove(name);
    }
    Ok(page)
}
