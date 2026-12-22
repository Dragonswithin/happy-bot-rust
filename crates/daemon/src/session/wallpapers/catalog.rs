//! The wallpapers on this computer, one entry each, for the chat's wallpaper
//! picker (reference `wallpaper_catalog.py`).
//!
//! KDE wallpapers are folder packages holding one picture per screen size, so
//! a plain file search would list each several times. `choices` reads them the
//! way System Settings does: the `wallpapers` folder of every XDG data
//! directory (the user's own first) plus `Wallpapers` in the Pictures folder.
//! A package (`metadata.json` and `contents/images`) is one entry named by its
//! `KPlugin.Name` and set as the package itself, with the picture nearest
//! 1920x1080 as its preview. Any other picture, loose or up to two plain
//! folders deep, is an entry named from its file name. Packages come first,
//! then pictures, each by name, at most `MAX_CHOICES`.
//!
//! Each entry is `{"name","target","preview","current"}`. `allowed` says
//! whether a path is one of today's choices, so `POST /wallpapers/set` can set
//! nothing else. Reading is cached for 30 seconds and never writes. Callers
//! run it on the blocking pool.
use crate::session::{platform, store};
use happy_bot_platform::{DesktopPlatform, Native};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

const IMAGE_EXTENSIONS: [&str; 6] = ["jpg", "jpeg", "png", "webp", "avif", "jxl"];
const PREVIEW: (i64, i64) = (1920, 1080);
const MAX_DEPTH: u8 = 2;
const MAX_CHOICES: usize = 120;
const CACHE: Duration = Duration::from_secs(30);
type Cached = Option<(Instant, Vec<Value>)>;
static READ: Mutex<Cached> = Mutex::new(None);

fn image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_lowercase().as_str()))
}
fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}
/// Where wallpapers are kept, the user's own first.
fn folders(overrides: &BTreeMap<String, String>) -> Vec<PathBuf> {
    let home = platform::home();
    let data_home = happy_bot_platform::xdg("XDG_DATA_HOME", &home.join(".local/share"));
    let dirs = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let pictures = Native
        .folders(overrides)
        .remove("Pictures")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && *p != home)
        .unwrap_or_else(|| home.join("Pictures"));
    let mut candidates = vec![data_home.join("wallpapers"), pictures.join("Wallpapers")];
    candidates.extend(
        dirs.split(':')
            .filter(|d| d.starts_with('/'))
            .map(|d| Path::new(d).join("wallpapers")),
    );
    let mut found: Vec<PathBuf> = vec![];
    for dir in candidates {
        if dir.is_dir() && !found.iter().any(|f| real(f) == real(&dir)) {
            found.push(dir);
        }
    }
    found
}
fn package_name(dir: &Path) -> String {
    let meta = store::json(&dir.join("metadata.json"), Value::Null).unwrap_or_default();
    meta["KPlugin"]["Name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map_or_else(
            || {
                dir.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            },
            str::to_owned,
        )
}
/// The package picture nearest 1920x1080, landscape preferred.
fn preview(images: &Path) -> Option<PathBuf> {
    let mut best: Option<((u8, i64), PathBuf)> = None;
    for entry in fs::read_dir(images).ok()?.flatten() {
        let path = entry.path();
        if !image(&path) {
            continue;
        }
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let (w, h) = stem
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse::<i64>().ok()?, h.parse::<i64>().ok()?)))
            .unwrap_or(PREVIEW);
        let key = (
            u8::from(w < h),
            (w - PREVIEW.0).abs() + (h - PREVIEW.1).abs(),
        );
        if best
            .as_ref()
            .is_none_or(|(k, p)| key < *k || key == *k && path < *p)
        {
            best = Some((key, path));
        }
    }
    best.map(|(_, p)| p)
}
fn picture_name(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = stem
        .split(['_', '-'])
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ");
    if name.is_empty() {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    } else {
        name
    }
}
fn walk(
    dir: &Path,
    depth: u8,
    packages: &mut BTreeMap<String, Value>,
    pictures: &mut BTreeMap<String, Value>,
) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for entry in entries {
        let name = entry
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if name.starts_with('.') || entry.is_symlink() && !entry.exists() {
            continue;
        }
        if entry.is_dir() {
            let images = entry.join("contents/images");
            if entry.join("metadata.json").is_file() && images.is_dir() {
                if let Some(shown) = preview(&images)
                    && !packages.contains_key(&name)
                {
                    packages.insert(
                        name,
                        json!({"name":package_name(&entry),"target":entry,"preview":shown}),
                    );
                }
            } else if depth < MAX_DEPTH {
                walk(&entry, depth + 1, packages, pictures);
            }
        } else if image(&entry) {
            let key = entry.to_string_lossy().into_owned();
            pictures.entry(key).or_insert_with(
                || json!({"name":picture_name(&entry),"target":entry,"preview":entry}),
            );
        }
    }
}
fn read(overrides: &BTreeMap<String, String>) -> Vec<Value> {
    let (mut packages, mut pictures) = (BTreeMap::new(), BTreeMap::new());
    for root in folders(overrides) {
        walk(&root, 1, &mut packages, &mut pictures);
    }
    let by_name = |list: BTreeMap<String, Value>| {
        let mut items: Vec<Value> = list.into_values().collect();
        items.sort_by_key(|v| v["name"].as_str().unwrap_or_default().to_lowercase());
        items
    };
    let mut all = by_name(packages);
    all.extend(by_name(pictures));
    all.truncate(MAX_CHOICES);
    all
}
/// Whether two paths name the same file or package.
pub(super) fn same(first: &str, second: &str) -> bool {
    !first.is_empty()
        && real(Path::new(first.trim_end_matches('/')))
            == real(Path::new(second.trim_end_matches('/')))
}
/// The wallpapers to choose from, with `current` marking `shown`.
pub(super) fn choices(overrides: &BTreeMap<String, String>, shown: &str) -> Vec<Value> {
    let mut cache = READ.lock().unwrap_or_else(|e| e.into_inner());
    if cache.as_ref().is_none_or(|(at, _)| at.elapsed() > CACHE) {
        *cache = Some((Instant::now(), read(overrides)));
    }
    let mut found = cache.as_ref().map(|(_, v)| v.clone()).unwrap_or_default();
    drop(cache);
    for item in &mut found {
        item["current"] = same(shown, item["target"].as_str().unwrap_or_default()).into();
    }
    found
}
/// Whether `target` is one of the wallpapers offered now.
pub(super) fn allowed(overrides: &BTreeMap<String, String>, target: &str) -> bool {
    choices(overrides, "")
        .iter()
        .any(|item| same(target, item["target"].as_str().unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packages_are_one_entry_with_a_near_hd_preview() {
        let dir = tempfile::tempdir().unwrap();
        let next = dir.path().join("Next/contents/images");
        fs::create_dir_all(&next).unwrap();
        fs::write(
            dir.path().join("Next/metadata.json"),
            r#"{"KPlugin":{"Name":"Next"}}"#,
        )
        .unwrap();
        for size in ["5120x2880.png", "1920x1080.png", "1080x1920.png"] {
            fs::write(next.join(size), b"png").unwrap();
        }
        fs::create_dir_all(dir.path().join("mine/deeper/too-deep")).unwrap();
        fs::write(dir.path().join("mine/blue_sky-day.jpg"), b"jpg").unwrap();
        fs::write(dir.path().join("mine/deeper/too-deep/hidden.png"), b"png").unwrap();
        fs::write(dir.path().join("notes.txt"), b"txt").unwrap();
        let (mut packages, mut pictures) = (BTreeMap::new(), BTreeMap::new());
        walk(dir.path(), 1, &mut packages, &mut pictures);
        assert_eq!(packages.len(), 1);
        assert!(
            packages["Next"]["preview"]
                .as_str()
                .unwrap()
                .ends_with("1920x1080.png")
        );
        let names: Vec<_> = pictures
            .values()
            .map(|v| v["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["blue sky day"]);
        assert!(same(
            &dir.path().join("Next/").to_string_lossy(),
            &dir.path().join("Next").to_string_lossy()
        ));
    }
}
