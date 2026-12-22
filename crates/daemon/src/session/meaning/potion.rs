//! Model2Vec Potion uses a fixed uncased WordPiece tokenizer and a single
//! matrix of little-endian F32 rows. Validate the pinned input before parsing.
use crate::session::{
    Session,
    api::{self, Fault, Result},
    downloads, platform, store,
};
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

pub(super) struct Weights {
    pub id: &'static str,
    revision: &'static str,
    dim: usize,
    config: &'static str,
    tensor: &'static str,
}
const TOKENIZER: &str = "e67e803f624fb4d67dea1c730d06e1067e1b14d830e2c2202569e3ef0f70bb50";
const ROWS: usize = 29528;
pub(super) const MODELS: [Weights; 2] = [
    Weights {
        id: "potion-base-2M",
        revision: "389b9f64be5aa4ae7a6bc6fe95ef20ce485ae5da",
        dim: 64,
        config: "b2a89173391ca774c2d7323090a993a9a1553faa5b40eb37bb7cec6685fbea47",
        tensor: "f95ffde02ad06f63ae38eb9d400038cd5ccaf8411ec3cb650c6025113f96cbb8",
    },
    Weights {
        id: "potion-base-8M",
        revision: "bf8b056651a2c21b8d2565580b8569da283cab23",
        dim: 256,
        config: "2a6ac0e9aaa356a68a5688070db78fc3a464fefe85d2f06a1905ce3718687553",
        tensor: "f65d0f325faadc1e121c319e2faa41170d3fa07d8c89abd48ca5358d9a223de2",
    },
];
fn invalid() -> Fault {
    Fault::failed("Check the installed file search model or restart indexing.")
}
pub(super) fn spec(name: &str) -> Result<&'static Weights> {
    MODELS.iter().find(|m| m.id == name).ok_or_else(invalid)
}
impl Weights {
    fn root(&self) -> PathBuf {
        platform::data_root()
            .join("features/file-embeddings")
            .join(self.id)
    }
    fn files(&self) -> [(&'static str, usize, &'static str); 3] {
        [
            (
                "config.json",
                if self.dim == 64 { 200 } else { 202 },
                self.config,
            ),
            ("tokenizer.json", 683666, TOKENIZER),
            ("model.safetensors", 88 + 4 * ROWS * self.dim, self.tensor),
        ]
    }
    pub fn describe(&self) -> Value {
        let files = self.files();
        let installed = files.iter().all(|(name, n, _)| {
            self.root()
                .join(name)
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() == *n as u64)
        });
        json!({"id":self.id,"size":(files[1].1+files[2].1).div_ceil(100000) as f64/10.,"installed":installed})
    }
    pub async fn prepare(&self, s: &Session) -> Result<()> {
        let root = self.root();
        if root
            .ancestors()
            .take(3)
            .any(|p| p.is_symlink() && !platform::locations::valid_link("search", p))
        {
            return Err(store::storage());
        }
        for (file, size, digest) in self.files() {
            let url = format!(
                "https://huggingface.co/minishlab/{}/resolve/{}/{file}",
                self.id, self.revision
            );
            downloads::verified(s, &url, &root.join(file), size, digest).await?;
        }
        Ok(())
    }
    fn read(&self) -> Result<Encoder> {
        let load = |i: usize| {
            let (name, len, digest) = self.files()[i];
            let p = self.root().join(name);
            if p.is_symlink() {
                return Err(invalid());
            }
            store::bytes(&p, len as u64)
                .map_err(|_| invalid())?
                .filter(|b| b.len() == len && store::hash(b) == digest)
                .ok_or_else(invalid)
        };
        let tokens: Value = serde_json::from_slice(&load(1)?).map_err(|_| invalid())?;
        let vocab =
            serde_json::from_value::<HashMap<String, usize>>(tokens["model"]["vocab"].clone())
                .map_err(|_| invalid())?;
        let tensor = load(2)?;
        let header: Value = serde_json::from_slice(&tensor[8..88]).map_err(|_| invalid())?;
        let data = &header["embeddings"];
        if data["shape"] != json!([ROWS, self.dim])
            || data["dtype"] != "F32"
            || vocab.values().any(|&i| i >= ROWS)
        {
            return Err(invalid());
        }
        let rows = tensor[88..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| f32::from_le_bytes(*chunk))
            .collect();
        Ok(Encoder {
            id: self.id,
            dim: self.dim,
            vocab,
            rows,
        })
    }
    pub async fn encoder(&'static self, s: &Session) -> Result<Arc<Encoder>> {
        let mut cached = s.meaning.cached.lock().await;
        if let Some(model) = &*cached
            && model.id == self.id
        {
            return Ok(model.clone());
        }
        let model = Arc::new(api::blocking(move || self.read()).await?);
        *cached = Some(model.clone());
        Ok(model)
    }
}

pub(super) struct Encoder {
    id: &'static str,
    dim: usize,
    vocab: HashMap<String, usize>,
    rows: Vec<f32>,
}
fn split(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(c as u32,0x2000..=0x206f|0x3000..=0x303f|0x3400..=0x4dbf|0x4e00..=0x9fff|0xf900..=0xfaff|0x20000..=0x2a6df)
}
impl Encoder {
    fn pieces(&self, word: &str, out: &mut Vec<usize>) {
        if word.is_empty() || word.chars().count() > 100 {
            return;
        }
        if let Some(&i) = self.vocab.get(word) {
            out.push(i);
            return;
        }
        let initial = out.len();
        let mut remaining = word;
        while !remaining.is_empty() {
            let part = if out.len() == initial {
                remaining.to_string()
            } else {
                format!("##{remaining}")
            };
            let marker = part.len() - remaining.len();
            let Some((end, &id)) = part
                .char_indices()
                .map(|(i, c)| i + c.len_utf8())
                .rev()
                .take_while(|&i| i > marker)
                .find_map(|i| self.vocab.get(&part[..i]).map(|id| (i, id)))
            else {
                out.truncate(initial);
                return;
            };
            out.push(id);
            remaining = &remaining[end - marker..];
        }
    }
    fn tokens(&self, text: &str) -> Vec<usize> {
        let mut ids = vec![];
        let mut word = String::new();
        for c in text.to_lowercase().nfd().filter(|&c| !is_combining_mark(c)) {
            if c.is_whitespace() || split(c) {
                self.pieces(&word, &mut ids);
                word.clear();
                if !c.is_whitespace() {
                    self.pieces(c.encode_utf8(&mut [0u8; 4]), &mut ids)
                }
                if ids.len() >= 512 {
                    break;
                }
            } else if !c.is_control() && c != '\u{fffd}' {
                word.push(c)
            }
        }
        self.pieces(&word, &mut ids);
        ids.truncate(512);
        ids
    }
    pub fn encode(&self, text: &str) -> Vec<f32> {
        let mut vector = vec![0f32; self.dim];
        for id in self.tokens(text) {
            for (value, weight) in vector
                .iter_mut()
                .zip(&self.rows[id * self.dim..(id + 1) * self.dim])
            {
                *value += weight
            }
        }
        let length = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
        if length > 0. {
            for v in &mut vector {
                *v /= length
            }
        }
        vector
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tokenizer_skips_unknown_words_and_handles_accents() {
        let model = Encoder {
            id: "test",
            dim: 1,
            rows: vec![1.; 4],
            vocab: HashMap::from([
                ("coffee".into(), 0),
                ("##s".into(), 1),
                (",".into(), 2),
                ("cafe".into(), 3),
            ]),
        };
        assert_eq!(model.tokens("Coffees, coffeed CAFÉ"), vec![0, 1, 2, 3]);
        assert_eq!(model.encode("unavailable"), vec![0.]);
        assert_eq!(model.encode("café"), vec![1.]);
    }
}
