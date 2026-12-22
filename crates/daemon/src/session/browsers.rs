//! Opt-in, local browser suggestions, and the bookmarks behind the assistant's
//! `browser_bookmarks` tool (`marked`, read when the user asks, whatever the search toggles).
//! Open a private snapshot of the selected metadata database, never the user's browser
//! through a remote-control interface.
use super::{Session, platform, store, web};
use base64::{Engine, engine::general_purpose::STANDARD};
use happy_bot_core::site_identity;
use rusqlite::{Connection, OpenFlags, named_params};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Read,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Copy, Clone, PartialEq, Eq)]
enum Family {
    Firefox,
    Chromium,
    Ladybird,
}
struct Profile {
    family: Family,
    name: &'static str,
    icon: &'static str,
    dir: PathBuf,
    bookmarks: PathBuf,
}
struct Page {
    title: String,
    url: String,
    browser: &'static str,
    icon: &'static str,
    visits: Option<u64>,
    last: f64,
}
type Record = (String, String, Option<u64>, f64);
const LIMIT: usize = 50_000;
fn folders(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_lowercase();
            !["backup", "back-", "crashrecovery"]
                .iter()
                .any(|p| name.contains(p))
        })
        .take(512)
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}
fn profiles() -> Vec<Profile> {
    let home = platform::home();
    let config = platform::config_root();
    let flat = home.join(".var/app");
    let mut out = Vec::new();
    for (name, icon, path, id) in [
        (
            "Firefox",
            "firefox",
            ".mozilla/firefox",
            "org.mozilla.firefox",
        ),
        (
            "LibreWolf",
            "librewolf",
            ".librewolf",
            "io.gitlab.librewolf-community",
        ),
        ("Floorp", "floorp", ".floorp", "one.ablaze.floorp"),
        ("Zen", "zen-browser", ".zen", "app.zen_browser.zen"),
        ("Waterfox", "waterfox", ".waterfox", "net.waterfox.waterfox"),
    ] {
        for root in [home.join(path), flat.join(id).join(path)] {
            for dir in folders(&root) {
                if dir.join("places.sqlite").is_file() {
                    out.push(Profile {
                        name,
                        icon,
                        dir: dir.clone(),
                        family: Family::Firefox,
                        bookmarks: dir.join("places.sqlite"),
                    })
                }
            }
        }
    }
    for (name, icon, path, id) in [
        ("Chromium", "chromium", "chromium", "org.chromium.Chromium"),
        (
            "Chrome",
            "google-chrome",
            "google-chrome",
            "com.google.Chrome",
        ),
        (
            "Brave",
            "brave-browser",
            "BraveSoftware/Brave-Browser",
            "com.brave.Browser",
        ),
        ("Vivaldi", "vivaldi", "vivaldi", "com.vivaldi.Vivaldi"),
        (
            "Edge",
            "microsoft-edge",
            "microsoft-edge",
            "com.microsoft.Edge",
        ),
        ("Opera", "opera", "opera", "com.opera.Opera"),
    ] {
        for root in [config.join(path), flat.join(id).join("config").join(path)] {
            for dir in std::iter::once(root.clone()).chain(folders(&root)) {
                if dir.join("Bookmarks").is_file() || dir.join("History").is_file() {
                    out.push(Profile {
                        name,
                        icon,
                        family: Family::Chromium,
                        bookmarks: dir.join("Bookmarks"),
                        dir,
                    })
                }
            }
        }
    }
    let lady = flat.join("org.ladybird.Ladybird");
    let data = platform::data_root();
    for (cfg, data) in [
        (config, data.parent().unwrap_or(&data).to_owned()),
        (lady.join("config"), lady.join("data")),
    ] {
        let prefix = cfg.join("Ladybird/Profiles");
        let base = data.join("Ladybird/Profiles");
        let mut names = HashSet::new();
        for path in folders(&prefix).into_iter().chain(folders(&base)) {
            if let Some(id) = path.file_name()
                && names.insert(id.to_owned())
            {
                out.push(Profile {
                    name: "Ladybird",
                    icon: "org.ladybird.Ladybird",
                    family: Family::Ladybird,
                    dir: base.join(id),
                    bookmarks: prefix.join(id).join("Bookmarks.json"),
                })
            }
        }
    }
    out.truncate(48);
    out
}
/// A busy browser can keep a WAL. Include it, but never create a WAL index
/// alongside the original. SQLite only writes its temporary state in our copy.
pub(super) fn snapshot<T>(
    file: &Path,
    read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Option<T> {
    let name = file.file_name()?.to_str()?;
    let dir = tempfile::Builder::new()
        .prefix("index-")
        .tempdir_in(platform::runtime_root())
        .ok()?;
    let dest = dir.path().join("snapshot.db");
    for suffix in ["", "-wal", "-journal"] {
        let input = file.with_file_name(format!("{name}{suffix}"));
        if !suffix.is_empty() && !input.exists() {
            continue;
        }
        let data = fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
            .open(&input)
            .ok()?;
        let meta = data.metadata().ok()?;
        const CAP: u64 = 384 * 1024 * 1024;
        if !meta.is_file() || meta.len() > CAP {
            return None;
        }
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(dir.path().join(format!("snapshot.db{suffix}")))
            .ok()?;
        if std::io::copy(&mut data.take(CAP + 1), &mut output).ok()? > CAP {
            return None;
        }
    }
    let mut conn = Connection::open_with_flags(
        dest,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    conn.execute_batch("PRAGMA trusted_schema=OFF;PRAGMA query_only=ON;PRAGMA temp_store=MEMORY;")
        .ok()?;
    let start = Instant::now();
    conn.progress_handler(
        20_000,
        Some(move || start.elapsed() > Duration::from_millis(750)),
    )
    .ok()?;
    read(&conn).ok()
}
fn bookmarks(doc: &Value, rows: &mut Vec<Record>) {
    if rows.len() >= LIMIT {
        return;
    }
    if let Some(url) = doc["url"].as_str()
        && matches!(doc["type"].as_str(), Some("url" | "bookmark"))
    {
        let title = doc["name"]
            .as_str()
            .or_else(|| doc["title"].as_str())
            .unwrap_or_default();
        rows.push((url.to_owned(), title.to_owned(), None, 0.))
    }
    for item in doc["children"].as_array().into_iter().flatten() {
        bookmarks(item, rows)
    }
}

impl Profile {
    fn load(&self, marked: bool, history: bool, revision: f64, pages: &mut Vec<Page>) {
        let mut rows = Vec::new();
        if marked
            && self.family != Family::Firefox
            && !self.bookmarks.is_symlink()
            && let Ok(data) = store::json(&self.bookmarks, Value::Null)
        {
            for root in data["roots"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.values())
                .chain(data["items"].as_array().into_iter().flatten())
            {
                bookmarks(root, &mut rows)
            }
        }
        if history || marked && self.family == Family::Firefox {
            let (file, table, col, count, scale, offset) = match self.family {
                Family::Firefox => (
                    "places.sqlite",
                    "moz_places",
                    "last_visit_date",
                    "(SELECT count(*) FROM moz_historyvisits WHERE place_id=p.id AND visit_date>=?1)",
                    1e6,
                    0.,
                ),
                Family::Ladybird => ("History.db", "History", "last_visited_time", "1", 1., 0.),
                Family::Chromium => (
                    "History",
                    "urls",
                    "last_visit_time",
                    "(SELECT count(*) FROM visits WHERE visits.url=p.id AND visit_time>=?1)",
                    1e6,
                    11644473600.,
                ),
            };
            snapshot(&self.dir.join(file), |conn| {
                if marked&&self.family==Family::Firefox&&let Ok(mut st)=conn.prepare("SELECT p.url,b.title FROM moz_bookmarks b JOIN moz_places p ON p.id=b.fk WHERE b.type=1 LIMIT 50000"){
                    rows.extend(st.query_map([],|r|Ok((r.get(0)?,r.get(1).unwrap_or_default(),None,0.)))?.flatten());
                }
                if history {
                    let count = if revision > 0. { count } else { "visit_count" };
                    let filter = if self.family == Family::Ladybird {
                        ""
                    } else {
                        "hidden=0 AND "
                    };
                    let mut stmt=conn.prepare(&format!("SELECT url,title,{count},{col} FROM {table} p WHERE {filter}{col}>=?1 ORDER BY {col} DESC LIMIT 5000"))?;
                    let cutoff = (revision.max(store::now() - 90. * 86400.) + offset) * scale;
                    rows.extend(
                        stmt.query_map([cutoff], |r| {
                            Ok((
                                r.get(0)?,
                                r.get(1).unwrap_or_default(),
                                Some(r.get::<_, i64>(2).unwrap_or_default().max(0) as u64),
                                r.get::<_, f64>(3)? / scale - offset,
                            ))
                        })?
                        .flatten(),
                    );
                }
                Ok(())
            });
        }
        for (url, title, visits, last) in rows {
            if pages.len() >= LIMIT {
                break;
            }
            if url.len() > 8192 || site_identity(&url).is_none() {
                continue;
            }
            pages.push(Page {
                url,
                title: title.chars().take(320).collect(),
                browser: self.name,
                icon: self.icon,
                visits,
                last,
            })
        }
    }
}
struct Index {
    at: Instant,
    key: (bool, bool, f64),
    pages: Arc<Vec<Page>>,
}
static INDEX: Mutex<Option<Index>> = Mutex::new(None);
/// Every bookmark of every profile as `(title, url, browser)`, for `browser_bookmarks`.
/// Unlike the search index this ignores the search toggles: the user asked the assistant.
pub(super) fn marked() -> Vec<(String, String, &'static str)> {
    let mut pages = Vec::new();
    for profile in profiles() {
        profile.load(true, false, 0., &mut pages);
    }
    pages
        .into_iter()
        .map(|p| (p.title, p.url, p.browser))
        .collect()
}
pub(super) fn forget() {
    if let Ok(mut index) = INDEX.lock() {
        *index = None
    }
}
fn index(s: &Session, since: f64) -> Arc<Vec<Page>> {
    let ui = &s.settings().value.ui;
    let (marks, history) = (ui.search_bookmarks, ui.search_history);
    if !marks && !history {
        return Default::default();
    }
    let key = (marks, history, since);
    let Ok(mut cache) = INDEX.lock() else {
        return Default::default();
    };
    if let Some(c) = cache.as_ref()
        && c.key == key
        && c.at.elapsed() < Duration::from_secs(60)
    {
        return c.pages.clone();
    }
    let mut rows = Vec::new();
    let start = Instant::now();
    for p in profiles() {
        p.load(marks, history, since, &mut rows);
        if rows.len() >= LIMIT || start.elapsed() > Duration::from_secs(4) {
            break;
        }
    }
    let pages = Arc::new(rows);
    *cache = Some(Index {
        key,
        pages: pages.clone(),
        at: Instant::now(),
    });
    pages
}
#[derive(Default)]
struct Site {
    visits: u64,
    latest: f64,
    location: String,
    title: String,
    titled: f64,
}
pub(super) fn frequent(s: &Session, since: f64) -> Vec<Value> {
    if !s.settings().value.ui.search_history {
        return vec![];
    }
    let mut totals = HashMap::<String, Site>::new();
    for page in index(s, since).iter() {
        let Some(count) = page.visits.filter(|&v| v > 0) else {
            continue;
        };
        let Some((key, home)) = site_identity(&page.url) else {
            continue;
        };
        let site = totals.entry(key).or_default();
        site.visits = site.visits.saturating_add(count);
        if page.last > site.latest {
            site.latest = page.last;
            site.location = home.clone()
        }
        if page.last > site.titled
            && !page.title.trim().is_empty()
            && page.url.trim_end_matches('/') == home.trim_end_matches('/')
        {
            site.title = page.title.trim().chars().take(160).collect();
            site.titled = page.last;
        }
    }
    let mut values = totals.into_iter().collect::<Vec<_>>();
    values.sort_by(|(a, x), (b, y)| {
        y.visits
            .cmp(&x.visits)
            .then(y.latest.total_cmp(&x.latest))
            .then(a.cmp(b))
    });
    values.into_iter().map(|(host,v)|json!({"host":host,"location":v.location,"title":if v.title.is_empty(){&host}else{&v.title},"pinned":false})).collect()
}

pub(super) fn find(s: &Session, query: &str, since: f64) -> Vec<Value> {
    let pages = index(s, since);
    if pages.is_empty() {
        return vec![];
    }
    let lower = query.to_lowercase();
    let words = lower.split_whitespace().collect::<Vec<_>>();
    let mut pages = pages
        .iter()
        .filter(|p| {
            let haystack = format!("{} {}", p.title, p.url).to_lowercase();
            words.iter().all(|w| haystack.contains(w))
        })
        .collect::<Vec<_>>();
    pages.sort_by(|a, b| {
        a.visits
            .is_some()
            .cmp(&b.visits.is_some())
            .then(b.visits.cmp(&a.visits))
            .then(b.last.total_cmp(&a.last))
    });
    let mut counts = [0, 0];
    let mut seen = HashSet::new();
    let removed = web::removed();
    let ui = &s.settings().value.ui;
    let mut out = Vec::new();
    for p in pages {
        let visited = p.visits.is_some();
        if visited && (!ui.search_history || p.last <= removed[&p.url].as_f64().unwrap_or_default())
            || !visited && !ui.search_bookmarks
            || !seen.insert(p.url.trim_end_matches('/').to_lowercase())
        {
            continue;
        }
        let count = &mut counts[usize::from(visited)];
        if *count >= 4 {
            continue;
        }
        *count += 1;
        let Some((host, _)) = site_identity(&p.url) else {
            continue;
        };
        let (label, kind) = if visited {
            ("Visited", "visited")
        } else {
            ("Bookmark", "bookmark")
        };
        let subtitle = format!("{label} · {host} · {}", p.browser);
        out.push(json!({"kind":"quick","title":if p.title.is_empty(){&p.url}else{&p.title},"subtitle":subtitle,"icon":p.icon,"site_host":host,
            "action":{"type":kind,"target":p.url}}))
    }
    out
}

fn favicon(data: &[u8]) -> Option<String> {
    let mime = match data {
        [137, 80, 78, 71, 13, 10, 26, 10, ..] => "png",
        [0, 0, 1, 0, ..] => "x-icon",
        [255, 216, 255, ..] => "jpeg",
        [71, 73, 70, 56, ..] => "gif",
        [82, 73, 70, 70, _, _, _, _, 87, 69, 66, 80, ..] => "webp",
        _ => return None,
    };
    Some(format!(
        "data:image/{mime};base64,{}",
        STANDARD.encode(data)
    ))
}
pub(super) fn icons(sites: &mut [Value]) {
    let start = Instant::now();
    if sites.is_empty() {
        return;
    }
    for profile in profiles() {
        if sites.iter().all(|r| r["favicon"].is_string())
            || start.elapsed() > Duration::from_secs(2)
        {
            break;
        }
        let (file, stmt) = match profile.family {
            Family::Firefox => (
                "favicons.sqlite",
                "SELECT p.page_url AS url,i.width,i.data AS image FROM moz_pages_w_icons p JOIN moz_icons_to_pages l ON l.page_id=p.id JOIN moz_icons i ON i.id=l.icon_id WHERE p.page_url>=:origin AND p.page_url<:end UNION ALL SELECT :origin,width,data FROM moz_icons WHERE root=1 AND icon_url>=:origin AND icon_url<:end",
            ),
            Family::Chromium => (
                "Favicons",
                "SELECT m.page_url AS url,b.width,b.image_data AS image FROM icon_mapping m JOIN favicon_bitmaps b ON b.icon_id=m.icon_id WHERE m.page_url>=:origin AND m.page_url<:end",
            ),
            Family::Ladybird => (
                "History.db",
                "SELECT h.url,48 AS width,f.png_data AS image FROM History h JOIN Favicons f ON f.hash=h.favicon_hash WHERE h.url>=:origin AND h.url<:end",
            ),
        };
        if !profile.dir.join(file).is_file() {
            continue;
        }
        snapshot(&profile.dir.join(file), |conn| {
            let mut stmt=conn.prepare(&format!("SELECT image FROM ({stmt}) WHERE length(image) BETWEEN 1 AND 65536 ORDER BY url!=:origin,abs(width-48) LIMIT 8"))?;
            for site in sites.iter_mut().take(16) {
                if site["favicon"].is_string() {
                    continue;
                }
                let Some(home) = site["location"].as_str() else {
                    continue;
                };
                let mut urls = vec![home.to_owned()];
                if let Ok(url) = url::Url::parse(home)
                    && url.port().is_none()
                {
                    let host = url.host_str().unwrap_or_default();
                    let alternate = host
                        .strip_prefix("www.")
                        .map(String::from)
                        .unwrap_or_else(|| format!("www.{host}"));
                    for scheme in ["https", "http"] {
                        for hostname in [host, &alternate] {
                            let other = format!("{scheme}://{hostname}/");
                            if other != home
                                && site_identity(&other).is_some_and(|(h, _)| h == site["host"])
                            {
                                urls.push(other)
                            }
                        }
                    }
                }
                for origin in urls {
                    let end = format!("{}0", origin.trim_end_matches('/'));
                    let rows = stmt
                        .query_map(named_params! {":origin":origin,":end":end}, |r| {
                            r.get::<_, Vec<u8>>(0)
                        })?;
                    if let Some(icon) = rows.flatten().find_map(|v| favicon(&v)) {
                        site["favicon"] = icon.into();
                        break;
                    }
                }
            }
            Ok(())
        });
    }
}
