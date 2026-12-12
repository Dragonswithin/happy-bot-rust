//! Plasma's translated emoji table, a portable CLDR fallback and Unicode symbols.
use super::store;
use flate2::read::ZlibDecoder;
use serde_json::{Value, json};
use std::{collections::HashSet, io::Read, path::Path, sync::LazyLock};

struct Entry {
    glyph: String,
    name: String,
    keywords: Vec<String>,
    emoji: bool,
}
struct Bytes<'a>(&'a [u8]);
impl Bytes<'_> {
    fn length(&mut self) -> Option<usize> {
        let (n, tail) = self.0.split_at_checked(4)?;
        self.0 = tail;
        Some(u32::from_le_bytes(n.try_into().ok()?) as usize)
    }
    fn string(&mut self) -> Option<String> {
        let n = self.length()?;
        let (s, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(std::str::from_utf8(s).ok()?.into())
    }
}
fn decode(data: &[u8]) -> Option<Vec<Entry>> {
    // qCompress prefixes a big-endian length. The table uses little-endian
    // QDataStream integers and length-prefixed UTF-8 byte arrays.
    let (n, data) = data.split_at_checked(4)?;
    let n = u32::from_be_bytes(n.try_into().ok()?) as usize;
    if n > 8 * 1024 * 1024 {
        return None;
    }
    let mut raw = Vec::new();
    ZlibDecoder::new(data)
        .take(n as u64 + 1)
        .read_to_end(&mut raw)
        .ok()?;
    if raw.len() != n {
        return None;
    }
    let mut stream = Bytes(&raw);
    let size = stream.length()?;
    if !(1..=20000).contains(&size) {
        return None;
    }
    let mut rows = Vec::new();
    for _ in 0..size {
        let glyph = stream.string()?;
        let name = stream.string()?.to_lowercase();
        stream.length()?;
        let count = stream.length()?;
        if count > 512 || glyph.is_empty() || name.is_empty() {
            return None;
        }
        let keywords = (0..count)
            .map(|_| Some(stream.string()?.to_lowercase()))
            .collect::<Option<Vec<_>>>()?;
        rows.push(Entry {
            glyph,
            name,
            keywords,
            emoji: true,
        });
    }
    Some(rows)
}
fn portable() -> Vec<Entry> {
    emojis::iter()
        .map(|e| Entry {
            glyph: e.as_str().into(),
            name: e.name().to_lowercase(),
            keywords: e.shortcodes().map(|s| s.replace('_', " ")).collect(),
            emoji: true,
        })
        .collect()
}
static EMOJI: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    let full = locale.split(['.', '@']).next().unwrap_or("");
    for lang in [full, full.split('_').next().unwrap_or(""), "en"] {
        if !lang.is_empty()
            && lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && let Ok(Some(bytes)) = store::bytes(
                &Path::new("/usr/share/plasma/emoji").join(format!("{lang}.dict")),
                4 * 1024 * 1024,
            )
            && let Some(rows) = decode(&bytes)
        {
            return rows;
        }
    }
    portable()
});
static SYMBOLS: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    [
        (0xa1, 0xff),
        (0x391, 0x3c9),
        (0x2010, 0x205e),
        (0x2070, 0x209f),
        (0x20a0, 0x20c0),
        (0x2100, 0x214f),
        (0x2150, 0x218b),
        (0x2190, 0x21ff),
        (0x2200, 0x22ff),
        (0x2300, 0x23ff),
        (0x25a0, 0x25ff),
        (0x2600, 0x26ff),
        (0x2700, 0x27bf),
    ]
    .into_iter()
    .flat_map(|(a, b)| a..=b)
    .filter_map(char::from_u32)
    .filter_map(|c| {
        Some(Entry {
            glyph: c.to_string(),
            name: unicode_names2::name(c)?.to_string().to_lowercase(),
            keywords: vec![],
            emoji: false,
        })
    })
    .collect()
});

fn search<'a>(query: &str, table: &'a [Entry]) -> Vec<&'a Entry> {
    let words = query.split_whitespace().collect::<Vec<_>>();
    if words.is_empty() {
        return vec![];
    }
    let mut found: Vec<_> = table
        .iter()
        .filter_map(|row| {
            let mut whole = true;
            let mut named = true;
            for word in &words {
                let parts = row.name.split_whitespace();
                if !parts.clone().any(|p| p.starts_with(word)) {
                    if !row.keywords.iter().any(|s| s.starts_with(word)) {
                        return None;
                    }
                    named = false;
                }
                whole &= parts
                    .clone()
                    .any(|p| p == *word || p.strip_suffix("wards") == Some(*word));
            }
            Some((
                (row.name != query, !whole, !named, row.name.chars().count()),
                row,
            ))
        })
        .collect();
    found.sort_by_key(|v| v.0);
    found.into_iter().map(|v| v.1).collect()
}

fn row(entry: &Entry) -> Value {
    let mut name = entry.name.chars();
    let first = name.next().unwrap_or_default().to_uppercase();
    let title = format!("{first}{}", name.as_str());
    let (kind, icon) = if entry.emoji {
        ("Emoji".into(), "preferences-desktop-emoticons")
    } else {
        (
            format!(
                "Character · U+{:04X}",
                entry.glyph.chars().next().unwrap_or_default() as u32
            ),
            "accessories-character-map",
        )
    };
    json!({"kind":"quick","title":title,"glyph":entry.glyph,"subtitle":format!("{kind} · Enter copies it"),"icon":icon,"action":{"type":"character","target":entry.glyph}})
}
pub(super) fn find(text: &str) -> Vec<Value> {
    let said = text
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if !said.contains(' ') {
        return vec![];
    }
    let entries = if let Some(q) = ["emoji ", "emojis "]
        .iter()
        .find_map(|p| said.strip_prefix(p))
        .or_else(|| {
            [" emoji", " emojis"]
                .iter()
                .find_map(|p| said.strip_suffix(p))
        }) {
        search(q, &EMOJI)
    } else if let Some(q) = ["symbol ", "character ", "char "]
        .iter()
        .find_map(|p| said.strip_prefix(p))
        .or_else(|| {
            [" symbol", " character"]
                .iter()
                .find_map(|s| said.strip_suffix(s))
        })
        .or_else(|| said.ends_with(" sign").then_some(said.as_str()))
    {
        let mut hits = search(q, &SYMBOLS);
        hits.extend(search(q, &EMOJI));
        if let Some(q) = q.strip_suffix(" sign") {
            hits.extend(search(q, &EMOJI))
        }
        hits
    } else {
        SYMBOLS
            .iter()
            .chain(EMOJI.iter())
            .filter(|v| v.name == said)
            .collect()
    };
    let mut seen = HashSet::new();
    entries
        .into_iter()
        .filter(|v| seen.insert(&v.glyph))
        .take(8)
        .map(row)
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn symbols_by_name() {
        assert_eq!(find("euro sign")[0]["action"]["target"], "€");
        assert_eq!(find("EM DASH")[0]["glyph"], "—");
        assert_eq!(find("right arrow symbol")[0]["glyph"], "→");
        assert!(find("arrow").is_empty());
        assert!(find("tax return").is_empty());
        assert_eq!(search("red heart", &portable())[0].glyph, "❤️");
    }
    #[test]
    fn compressed_table() {
        for input in [b"invalid".as_slice(), &[], &[0xff; 10]] {
            assert!(decode(input).is_none())
        }
        if let Ok(data) = std::fs::read("/usr/share/plasma/emoji/en.dict") {
            let rows = decode(&data).unwrap();
            assert!(search("heart", &rows).len() > 5);
            assert!(decode(&data[..data.len() / 2]).is_none());
        }
    }
}
