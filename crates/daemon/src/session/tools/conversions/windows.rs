//! The one conversion that Windows has so far: the text on a picture.
//!
//! `conversions.rs` holds all of them for Linux, where separate programs do the
//! work. Here Windows' own text recognition reads the picture, in the languages
//! the user has set (`meaning::text::recognize`), so `language` has no effect.
use super::{Fault, Result, Value, gate, outputs::existing, required};
use crate::session::meaning::text;

pub(super) const NAMES: &[&str] = &["text_from_image"];
const LARGEST: u64 = 100 * 1024 * 1024;

pub(super) async fn run(ws: &str, _: &str, args: &Value) -> Result<String> {
    let source = existing(ws, required(args, "path")?)?;
    let picture = gate::work(move || {
        happy_bot_core::read_regular(&source, LARGEST)
            .map_err(|_| Fault::failed("could not read the picture"))
    })
    .await?;
    let found = text::recognize(&picture).await?;
    Ok(gate::shorten(if found.is_empty() {
        "No text was found in the picture.".into()
    } else {
        found
    }))
}
