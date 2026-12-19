//! Kiwix's published archives: addresses, listings, sizes and checksums.
//! Port of the reading half of the reference `kiwix_catalog.py`; downloading
//! is `fetch.rs`.
//!
//! Kiwix publishes ZIM archives under `BASE`, one directory per project
//! (`wikipedia`, `stack_exchange`, `devdocs`, `other`...). A directory is one
//! listing page naming every file with its rounded size. `books` keeps the
//! newest build of every book per directory for `LISTING_TTL`, because setup
//! reads a dozen directories and is reopened often; updates ask for it
//! `fresh`. `published_size` is a file's exact size and `published_sha256`
//! the digest Kiwix publishes beside it, always read from Kiwix itself.
//!
//! The HTTP client never uses a proxy, follows at most six redirects and only
//! to HTTPS addresses without credentials, and gives up after
//! `SOCKET_TIMEOUT` of silence. For process tests `HAPPY_BOT_KIWIX_BASE` may
//! name a loopback `http://127.0.0.1` base instead of Kiwix; mirrors are then
//! never contacted (`local_base`). Errors are plain messages as the reference
//! words them.
use regex::Regex;
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

const BASE: &str = "https://download.kiwix.org/zim";
const USER_AGENT: &str = "happy-bot-library/1";
pub(super) const FREE_SPACE_MARGIN: u64 = 5 * 1024 * 1024 * 1024;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(120);
const LISTING_TTL: Duration = Duration::from_secs(900);
const MAX_LISTING: usize = 32 * 1024 * 1024;

static LISTING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)href="(([A-Za-z0-9][A-Za-z0-9._-]*?)_(\d{4}-\d{2}[a-z]?)\.zim)"[^\n]*?\s(\d+(?:\.\d+)?[KMGT]?)\s*$"#)
        .unwrap()
});
type Kept = BTreeMap<String, (Instant, Arc<Listing>)>;
static KEPT: Mutex<Kept> = Mutex::new(BTreeMap::new());

/// The newest published build of one book.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Published {
    pub name: String,
    pub build: String,
    /// Bytes as the listing rounds them; `published_size` is exact.
    pub size: u64,
}
pub(super) type Listing = BTreeMap<String, Published>;

pub(super) type Fallible<T> = Result<T, String>;

/// Kiwix's base address, or a loopback test base.
/// Whether downloads come from a loopback test base instead of Kiwix.
pub(super) fn local_base() -> bool {
    base().1
}
fn base() -> (String, bool) {
    match std::env::var("HAPPY_BOT_KIWIX_BASE") {
        Ok(v) if v.starts_with("http://127.0.0.1:") => (v.trim_end_matches('/').to_owned(), true),
        _ => (BASE.to_owned(), false),
    }
}
pub(super) fn address(directory: &str, name: &str) -> Fallible<String> {
    let valid = directory
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && directory
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'));
    if !valid {
        return Err(format!("'{directory}' is not one of Kiwix's folders"));
    }
    Ok(format!("{}/{directory}/{name}", base().0))
}
pub(super) fn client(limit: Option<Duration>) -> Fallible<reqwest::Client> {
    let local = base().1;
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        let url = attempt.url();
        if attempt.previous().len() >= 6
            || !url.username().is_empty()
            || url.password().is_some()
            || !(url.scheme() == "https" || local && url.host_str() == Some("127.0.0.1"))
        {
            attempt.stop()
        } else {
            attempt.follow()
        }
    });
    let mut builder = reqwest::Client::builder()
        .no_proxy()
        .user_agent(USER_AGENT)
        .redirect(policy)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(SOCKET_TIMEOUT);
    if let Some(limit) = limit {
        builder = builder.timeout(limit)
    }
    builder
        .build()
        .map_err(|_| "The network client could not start.".to_owned())
}
pub(super) fn plain(e: reqwest::Error) -> String {
    e.without_url().to_string()
}
async fn text(url: &str) -> Fallible<String> {
    let failed = |e: String| format!("Kiwix's list could not be read ({e})");
    let response = client(Some(Duration::from_secs(60)))?
        .get(url)
        .send()
        .await
        .map_err(|e| failed(plain(e)))?;
    if !response.status().is_success() {
        return Err(failed(format!("HTTP {}", response.status().as_u16())));
    }
    let mut response = response;
    let mut out = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| failed(plain(e)))? {
        if out.len() + chunk.len() > MAX_LISTING {
            return Err(failed("the list is too large".into()));
        }
        out.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// The newest build of every book on one of Kiwix's listing pages.
pub(super) fn parse_listing(listing: &str) -> Listing {
    let mut newest = Listing::new();
    for found in LISTING.captures_iter(listing) {
        let size = &found[4];
        let (number, unit) = size.split_at(size.trim_end_matches(['K', 'M', 'G', 'T']).len());
        let scale = match unit {
            "K" => 1u64 << 10,
            "M" => 1 << 20,
            "G" => 1 << 30,
            "T" => 1 << 40,
            _ => 1,
        };
        let bytes = (number.parse::<f64>().unwrap_or(0.0) * scale as f64) as u64;
        let (book, build) = (found[2].to_owned(), found[3].to_owned());
        if newest.get(&book).is_none_or(|kept| build > kept.build) {
            newest.insert(
                book,
                Published {
                    name: found[1].to_owned(),
                    build,
                    size: bytes,
                },
            );
        }
    }
    newest
}
/// The newest build of every book Kiwix publishes in `directory`, read again
/// when `fresh` or when the kept copy is older than `LISTING_TTL`.
pub(super) async fn books(directory: &str, fresh: bool) -> Fallible<Arc<Listing>> {
    let url = address(directory, "")?;
    if !fresh
        && let Some((when, kept)) = KEPT.lock().unwrap().get(&url)
        && when.elapsed() < LISTING_TTL
    {
        return Ok(kept.clone());
    }
    let found = Arc::new(parse_listing(&text(&url).await?));
    KEPT.lock()
        .unwrap()
        .insert(url, (Instant::now(), found.clone()));
    Ok(found)
}
/// The exact size of a published file, from Kiwix's own answer.
pub(super) async fn published_size(directory: &str, name: &str) -> Fallible<u64> {
    let response = client(Some(Duration::from_secs(60)))?
        .head(address(directory, name)?)
        .send()
        .await
        .map_err(|e| format!("Kiwix did not answer ({})", plain(e)))?;
    let length = response
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok());
    match length {
        Some(n) if response.status().is_success() => Ok(n),
        _ => Err(format!("Kiwix did not say how big {name} is")),
    }
}
pub(super) async fn published_sha256(directory: &str, name: &str) -> Fallible<String> {
    let text = text(&address(directory, &format!("{name}.sha256"))?).await?;
    let digest = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("Kiwix's checksum for {name} could not be read"));
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIKIPEDIA: &str = r#"<a href="wikipedia_en_all_maxi_2026-02.zim">wikipedia_en_all_maxi_2026-02.zim</a>   2026-02-26 02:08  115G
<a href="wikipedia_en_all_maxi_2026-08.zim">wikipedia_en_all_maxi_2026-08.zim</a>   2026-09-08 18:38  119G
<a href="wikipedia_en_all_mini_2026-09.zim">wikipedia_en_all_mini_2026-09.zim</a>   2026-09-17 04:44   13G
<a href="wikipedia_de_all_mini_2026-10.zim">wikipedia_de_all_mini_2026-10.zim</a>   2026-10-01 01:00  4.4G
<a href="wiktionary_de_all_nopic_2026-10a.zim">x</a>  2026-10-02 01:00  1.5G
<a href="wikipedia_en_all_mini_2026-09.zim.sha256">sha</a>  2026-09-17 04:44   97
"#;

    #[test]
    fn a_listing_gives_the_newest_build_of_every_book_with_its_size() {
        let found = parse_listing(WIKIPEDIA);
        assert_eq!(found.len(), 4);
        let maxi = &found["wikipedia_en_all_maxi"];
        assert_eq!(
            (maxi.name.as_str(), maxi.build.as_str()),
            ("wikipedia_en_all_maxi_2026-08.zim", "2026-08")
        );
        assert_eq!(maxi.size, 119 * (1 << 30));
        assert_eq!(
            found["wikipedia_de_all_mini"].size,
            (4.4 * (1u64 << 30) as f64) as u64
        );
        assert_eq!(found["wiktionary_de_all_nopic"].build, "2026-10a");
    }

    #[test]
    fn only_kiwix_folder_names_are_addressed() {
        assert!(
            address("stack_exchange", "x.zim")
                .unwrap()
                .ends_with("/stack_exchange/x.zim")
        );
        for bad in ["", "../etc", "Other", "a/b"] {
            assert!(address(bad, "").is_err(), "{bad}");
        }
    }
}
