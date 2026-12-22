//! Bringing one offline library book up to date safely. Port of the reference
//! `kiwix_catalog.update` and its helpers; reading Kiwix's lists is `kiwix.rs`.
//!
//! `update` is used by the background queue (`queue.rs`) and by the monthly
//! timer's job (`updates::scheduled`):
//! - one run per folder at a time, under an advisory lock on `OWN_LOCK`; a
//!   second run returns `Outcome::Busy`;
//! - an update of an archive in use (`existing`) refuses when its folder or
//!   file is missing, so an unmounted drive is not mistaken for a first
//!   download;
//! - a local build at least as new as the listing's is kept (a stale mirror
//!   never replaces a newer verified edition);
//! - the download goes to `NAME.zim.partial` and resumes with a Range request
//!   (up to `ATTEMPTS` tries, falling back to Kiwix itself); for a rest of at
//!   least `MIN_MIRROR_CHECK` the first of Kiwix's redirector and a few mirrors
//!   to deliver a 1 MiB range wins (`choose_mirror`);
//! - free space for the rest plus `FREE_SPACE_MARGIN` is checked first;
//! - the file is checked against Kiwix's published SHA-256; a mismatch deletes
//!   the partial file so the next run starts clean;
//! - only then is it renamed into place (atomic within the folder) and the
//!   older builds of the book deleted.
//!
//! `Watch` reports progress (`phase`, `book`, `done_bytes`, `total_bytes`) and
//! is polled between chunks and while hashing; a stop keeps the partial file.
//! Network reads are async; hashing runs on a blocking thread.
use super::{
    kiwix::{
        self, FREE_SPACE_MARGIN, Fallible, address, books, client, plain, published_sha256,
        published_size,
    },
    shelf::{self, OWN_LOCK},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{io::AsyncWriteExt, task::JoinSet};

const ATTEMPTS: u64 = 3;
const MIRROR_BASES: [&str; 3] = [
    "https://ftpmirror.your.org/pub/kiwix/zim",
    "https://ftp.fau.de/kiwix/zim",
    "https://mirror.accum.se/mirror/kiwix.org/zim",
];
const PROBE_BYTES: u64 = 1024 * 1024;
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const MIN_MIRROR_CHECK: u64 = 32 * 1024 * 1024;

/// One book to bring to its newest build. `existing` marks an update of an
/// archive already in `folder`, which must not be mistaken for a first
/// download when its drive is missing.
#[derive(Clone, Debug)]
pub(super) struct Download {
    pub book: String,
    pub directory: String,
    pub folder: PathBuf,
    pub existing: bool,
}
#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    Busy,
    Current(String),
    Downloaded { file: String, removed: Vec<String> },
}
/// How a download reports progress and learns that it should stop.
#[derive(Clone)]
pub(super) struct Watch {
    pub report: Arc<dyn Fn(Value) + Send + Sync>,
    pub stopped: Arc<dyn Fn() -> bool + Send + Sync>,
}
impl Watch {
    pub fn quiet() -> Self {
        Self {
            report: Arc::new(|_| {}),
            stopped: Arc::new(|| false),
        }
    }
}
/// The URL that first delivers the requested range completely, else Kiwix's
/// own address. Slow probes never hold up the transfer.
async fn choose_mirror(
    urls: Vec<String>,
    offset: u64,
    total: u64,
    watch: &Watch,
) -> Option<String> {
    let end = offset + PROBE_BYTES - 1;
    let mut probes = JoinSet::new();
    for url in urls {
        probes.spawn(async move {
            let mut response = client(Some(PROBE_TIMEOUT))
                .ok()?
                .get(&url)
                .header("Range", format!("bytes={offset}-{end}"))
                .send()
                .await
                .ok()?;
            let expected = format!("bytes {offset}-{end}/{total}");
            if response.status().as_u16() != 206
                || response
                    .headers()
                    .get("Content-Range")
                    .and_then(|v| v.to_str().ok())
                    != Some(&expected)
            {
                return None;
            }
            let mut remaining = PROBE_BYTES;
            while remaining > 0 {
                let chunk = response.chunk().await.ok()??;
                remaining = remaining.saturating_sub(chunk.len() as u64);
            }
            Some(response.url().to_string())
        });
    }
    let deadline = tokio::time::Instant::now() + PROBE_TIMEOUT;
    while let Ok(Some(done)) = tokio::time::timeout_at(deadline, probes.join_next()).await {
        if (watch.stopped)() {
            return None;
        }
        if let Ok(Some(url)) = done {
            return Some(url);
        }
    }
    None
}

async fn download(url: &str, partial: &Path, total: u64, watch: &Watch) -> Fallible<()> {
    let mut offset = tokio::fs::metadata(partial).await.map_or(0, |m| m.len());
    if offset == total && total > 0 {
        return Ok(()); // A stopped verification can reuse the completed download.
    }
    let mut request = client(None)?.get(url);
    if offset > 0 {
        request = request.header("Range", format!("bytes={offset}-"));
    }
    let mut response = request.send().await.map_err(plain)?;
    let status = response.status().as_u16();
    if offset > 0 {
        let expected = format!("bytes {offset}-{}/{total}", total - 1);
        if status != 206
            || response
                .headers()
                .get("Content-Range")
                .and_then(|v| v.to_str().ok())
                != Some(&expected)
        {
            return Err("The mirror could not resume from the saved position.".into());
        }
    } else if !response.status().is_success() {
        return Err(format!("HTTP Error {status}"));
    }
    let mut out = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(offset > 0)
        .truncate(offset == 0)
        .open(partial)
        .await
        .map_err(|e| e.to_string())?;
    let mut reported = Instant::now();
    while let Some(chunk) = response.chunk().await.map_err(plain)? {
        if (watch.stopped)() {
            out.flush().await.map_err(|e| e.to_string())?;
            return Err("The download was stopped; it continues from here next time.".into());
        }
        if offset + chunk.len() as u64 > total {
            return Err(
                "The download exceeded the size published by Kiwix. Check again later.".into(),
            );
        }
        out.write_all(&chunk).await.map_err(|e| e.to_string())?;
        offset += chunk.len() as u64;
        if reported.elapsed() >= Duration::from_millis(250) {
            (watch.report)(json!({"done_bytes":offset}));
            reported = Instant::now();
        }
    }
    out.flush().await.map_err(|e| e.to_string())?;
    (watch.report)(json!({"done_bytes":offset}));
    if offset != total {
        return Err(format!(
            "the download ended early ({offset} of {total} bytes)"
        ));
    }
    Ok(())
}
const STOPPED: &str = "The update was stopped. Retry to continue from the saved download.";
fn check(watch: &Watch) -> Fallible<()> {
    if (watch.stopped)() {
        return Err(STOPPED.into());
    }
    Ok(())
}
async fn sha256(path: PathBuf, watch: Watch) -> Fallible<String> {
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let mut digest = Sha256::new();
        let mut buffer = vec![0u8; 8 * 1024 * 1024];
        loop {
            let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            check(&watch)?;
            digest.update(&buffer[..n]);
        }
        Ok(crate::session::store::hex(&digest.finalize()))
    })
    .await
    .map_err(|_| "The checksum could not be computed.".to_owned())?
}
fn missing() -> String {
    "The archive is missing. Mount its storage or choose its new location in Offline library setup."
        .into()
}

/// Bring `job.book` in `job.folder` to the newest build (see the module docs).
pub(super) async fn update(job: &Download, watch: &Watch) -> Fallible<Outcome> {
    let folder = &job.folder;
    if !job.existing {
        crate::session::store::mkdir(folder).map_err(|e| e.to_string())?;
    } else if !folder.is_dir() {
        return Err(missing());
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(OWN_LOCK))
        .map_err(|e| e.to_string())?;
    let _lock = match nix::fcntl::Flock::lock(file, nix::fcntl::FlockArg::LockExclusiveNonblock) {
        Ok(lock) => lock,
        Err(_) => return Ok(Outcome::Busy),
    };
    let local: Vec<_> = shelf::archives(&[folder])
        .into_iter()
        .filter(|a| a.book == job.book)
        .collect();
    if job.existing && local.is_empty() {
        return Err(missing());
    }
    let listing = books(&job.directory, true).await?;
    let latest = listing
        .get(&job.book)
        .ok_or_else(|| format!("Kiwix no longer publishes {}", job.book))?
        .name
        .clone();
    if let Some(newest) = local.first()
        && newest.name() >= latest
    {
        return Ok(Outcome::Current(newest.name()));
    }
    let target = folder.join(&latest);
    let partial = folder.join(format!("{latest}.partial"));
    let total = published_size(&job.directory, &latest).await?;
    let mut have = std::fs::metadata(&partial).map_or(0, |m| m.len());
    if have > total {
        std::fs::remove_file(&partial).map_err(|e| e.to_string())?;
        have = 0;
    }
    let free = shelf::free_space(folder);
    let needed = total - have + FREE_SPACE_MARGIN;
    if free < needed {
        let gb = |n: u64| n as f64 / (1u64 << 30) as f64;
        return Err(format!(
            "Not enough free space: it needs {:.0} GB and {:.0} GB are free.",
            gb(needed),
            gb(free)
        ));
    }
    (watch.report)(
        json!({"phase":"downloading","book":job.book,"done_bytes":have,"total_bytes":total,"message":""}),
    );
    let official = address(&job.directory, &latest)?;
    let mut source = official.clone();
    if total - have >= MIN_MIRROR_CHECK && !kiwix::local_base() {
        check(watch)?;
        (watch.report)(json!({"phase":"checking_mirrors"}));
        let urls = std::iter::once(official.clone())
            .chain(
                MIRROR_BASES
                    .iter()
                    .map(|b| format!("{b}/{}/{latest}", job.directory)),
            )
            .collect();
        source = choose_mirror(urls, have, total, watch)
            .await
            .unwrap_or_else(|| official.clone());
        (watch.report)(json!({"phase":"downloading"}));
    }
    let mut problems = vec![];
    let mut done = false;
    for attempt in 0..ATTEMPTS {
        check(watch)?;
        match download(&source, &partial, total, watch).await {
            Ok(()) => {
                done = true;
                break;
            }
            Err(e) if (watch.stopped)() => return Err(e),
            Err(e) => {
                source = official.clone();
                problems.push(e);
                tokio::time::sleep(Duration::from_secs((5 * (attempt + 1)).min(30))).await;
            }
        }
    }
    if !done {
        let last = &problems[problems.len().saturating_sub(2)..];
        return Err(format!("The download kept failing: {}", last.join("; ")));
    }
    (watch.report)(json!({"phase":"verifying"}));
    let expected = published_sha256(&job.directory, &latest).await?;
    let digest = sha256(partial.clone(), watch.clone()).await?;
    check(watch)?;
    if digest != expected {
        let _ = std::fs::remove_file(&partial);
        return Err(format!(
            "{latest} did not match Kiwix's checksum, so it was deleted; it will be downloaded again."
        ));
    }
    std::fs::rename(&partial, &target).map_err(|e| e.to_string())?;
    let removed = local
        .iter()
        .map(|old| {
            let _ = std::fs::remove_file(&old.path);
            old.name()
        })
        .collect();
    Ok(Outcome::Downloaded {
        file: latest,
        removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// A loopback server answering every request with `status` and, for 206,
    /// a matching `Content-Range` for the probe of a 2 MiB file.
    fn server(status: u16) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/zim/other/x.zim", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buffer = [0u8; 4096];
                let _ = stream.read(&mut buffer);
                let range = if status == 206 {
                    "Content-Range: bytes 0-1048575/2097152\r\n"
                } else {
                    ""
                };
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {PROBE_BYTES}\r\n{range}Connection: close\r\n\r\n"
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&vec![7u8; PROBE_BYTES as usize]);
            }
        });
        url
    }

    #[tokio::test]
    async fn the_first_complete_matching_range_wins_else_kiwix_itself() {
        let (whole, good) = (server(200), server(206));
        let watch = Watch::quiet();
        let found = choose_mirror(
            vec![whole.clone(), good.clone()],
            0,
            2 * PROBE_BYTES,
            &watch,
        )
        .await;
        assert_eq!(found.as_deref(), Some(good.as_str()));
        assert_eq!(
            choose_mirror(vec![whole], 0, 2 * PROBE_BYTES, &watch).await,
            None
        );
        let wrong_total = choose_mirror(vec![good], 0, 3 * PROBE_BYTES, &watch).await;
        assert_eq!(wrong_total, None);
    }
}
