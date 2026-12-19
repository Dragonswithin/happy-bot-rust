//! Test-only writer of small, real ZIM archives for the offline library tests.
//!
//! Shared by the unit tests in `zim.rs`, `reader.rs` and `pages.rs` and by
//! the process-level contract test (`tests/contract/library.rs` includes this
//! file by path), so it depends only on std and the `zstd` crate. It is a port
//! of the reference `tests/library_fixtures.py` `make_zim`: entries live in
//! namespace `C`, sorted by path bytes, with a header, MIME list, directory
//! entries, the path pointer list and clusters as `zim.rs` reads them. A
//! `Zstd` entry goes in a really compressed cluster, `Xz` in a cluster only
//! marked as xz (its bytes are stored as they are, so readers must fall back),
//! `Wide` in a cluster with 8-byte offsets and `Plain` in an ordinary one.
//! `main` records the front page as Kiwix does, through the `W/mainPage`
//! redirect.
#![allow(dead_code)]
use std::{collections::BTreeMap, path::Path, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Packing {
    Plain,
    Wide,
    Zstd,
    Xz,
}
#[derive(Default)]
pub struct Zim {
    files: BTreeMap<String, (String, Vec<u8>, Packing)>,
    redirects: BTreeMap<String, String>,
    main: Option<String>,
}
impl Zim {
    pub fn file(mut self, path: &str, mime: &str, data: &[u8], packing: Packing) -> Self {
        self.files
            .insert(path.into(), (mime.into(), data.to_vec(), packing));
        self
    }
    pub fn redirect(mut self, from: &str, to: &str) -> Self {
        self.redirects.insert(from.into(), to.into());
        self
    }
    pub fn main(mut self, path: &str) -> Self {
        self.main = Some(path.into());
        self
    }
    pub fn write(self, path: &Path) -> PathBuf {
        let mut mimes: Vec<&str> = self.files.values().map(|f| f.0.as_str()).collect();
        mimes.sort();
        mimes.dedup();
        let mut names: Vec<(u8, String)> = self
            .files
            .keys()
            .chain(self.redirects.keys())
            .map(|n| (b'C', n.clone()))
            .collect();
        if self.main.is_some() {
            names.push((b'W', "mainPage".into()));
        }
        names.sort_by(|a, b| (a.0, a.1.as_bytes()).cmp(&(b.0, b.1.as_bytes())));
        let index = |ns: u8, name: &str| {
            names
                .iter()
                .position(|(n, p)| *n == ns && p == name)
                .unwrap() as u32
        };
        let mut clusters: Vec<Vec<u8>> = vec![];
        let mut placed = BTreeMap::new();
        for packing in [Packing::Plain, Packing::Zstd, Packing::Wide, Packing::Xz] {
            let members: Vec<_> = self.files.iter().filter(|(_, f)| f.2 == packing).collect();
            if members.is_empty() {
                continue;
            }
            let wide = packing == Packing::Wide;
            let width = if wide { 8 } else { 4 };
            let mut offsets = vec![];
            let mut position = (width * (members.len() + 1)) as u64;
            for (blob, (name, file)) in members.iter().enumerate() {
                placed.insert((*name).clone(), (clusters.len() as u32, blob as u32));
                offsets.push(position);
                position += file.1.len() as u64;
            }
            offsets.push(position);
            let mut body: Vec<u8> = offsets
                .iter()
                .flat_map(|o| o.to_le_bytes()[..width].to_vec())
                .collect();
            for (_, file) in &members {
                body.extend_from_slice(&file.1);
            }
            let (info, body) = match packing {
                Packing::Plain => (1u8, body),
                Packing::Wide => (0x11, body),
                Packing::Xz => (4, body),
                Packing::Zstd => (5, zstd::stream::encode_all(body.as_slice(), 3).unwrap()),
            };
            let mut cluster = vec![info];
            cluster.extend(body);
            clusters.push(cluster);
        }
        let mut entries = vec![];
        for (ns, name) in &names {
            let mut head = vec![];
            let redirect_to = if *ns == b'W' {
                Some(index(b'C', self.main.as_deref().unwrap()))
            } else {
                self.redirects.get(name).map(|to| index(b'C', to))
            };
            if let Some(target) = redirect_to {
                head.extend(0xFFFFu16.to_le_bytes());
                head.extend([0, *ns]);
                head.extend(0u32.to_le_bytes());
                head.extend(target.to_le_bytes());
            } else {
                let file = &self.files[name];
                let mime = mimes.iter().position(|m| *m == file.0).unwrap() as u16;
                let (cluster, blob) = placed[name];
                head.extend(mime.to_le_bytes());
                head.extend([0, *ns]);
                head.extend(0u32.to_le_bytes());
                head.extend(cluster.to_le_bytes());
                head.extend(blob.to_le_bytes());
            }
            head.extend(name.as_bytes());
            head.push(0);
            head.extend(name.as_bytes());
            head.push(0);
            entries.push(head);
        }
        let mut mime_list: Vec<u8> = mimes
            .iter()
            .flat_map(|m| [m.as_bytes(), b"\0"].concat())
            .collect();
        mime_list.push(0);
        let mut position = 80 + mime_list.len() as u64;
        let mut entry_positions = vec![];
        for entry in &entries {
            entry_positions.push(position);
            position += entry.len() as u64;
        }
        let path_pointers = position;
        position += 8 * entries.len() as u64;
        let mut cluster_positions = vec![];
        for cluster in &clusters {
            cluster_positions.push(position);
            position += cluster.len() as u64;
        }
        let cluster_pointers = position;
        let main = if self.main.is_some() {
            index(b'W', "mainPage")
        } else {
            0xFFFF_FFFF
        };
        let mut out = vec![];
        out.extend(0x044D_495Au32.to_le_bytes());
        out.extend(6u16.to_le_bytes());
        out.extend(3u16.to_le_bytes());
        out.extend([0u8; 16]);
        out.extend((entries.len() as u32).to_le_bytes());
        out.extend((clusters.len() as u32).to_le_bytes());
        out.extend(path_pointers.to_le_bytes());
        out.extend(0u64.to_le_bytes());
        out.extend(cluster_pointers.to_le_bytes());
        out.extend(80u64.to_le_bytes());
        out.extend(main.to_le_bytes());
        out.extend(0xFFFF_FFFFu32.to_le_bytes());
        out.extend((cluster_pointers + 8 * clusters.len() as u64).to_le_bytes());
        out.extend(mime_list);
        for entry in entries {
            out.extend(entry);
        }
        for p in entry_positions {
            out.extend(p.to_le_bytes());
        }
        for cluster in clusters {
            out.extend(cluster);
        }
        for p in cluster_positions {
            out.extend(p.to_le_bytes());
        }
        out.extend([0u8; 16]);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(path, out).unwrap();
        path.to_owned()
    }
}
