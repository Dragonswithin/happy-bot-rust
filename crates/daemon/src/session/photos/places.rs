//! Place names for GPS positions, offline: the nearest town to where a photo
//! was taken (reference `place_names.py`).
//!
//! The own photo index (`index.rs`) names a photo's place ("Paris,
//! Île-de-France, France") from the GPS position in the file
//! (`details.rs`). The names come from GeoNames (geonames.org, CC BY 4.0):
//! every town of more than 1,000 people (`cities1000.zip`, about 11 MB), with
//! the names of regions (`admin1CodesASCII.txt`) and countries
//! (`countryInfo.txt`).
//!
//! `prepare` downloads the three files once over HTTPS without a proxy
//! (refused under Local Only) and builds one SQLite table,
//! `places(lat, lon, name, region, country)`, published at `database_path`
//! (the `photo_index` feature location, `<data>/features/place-names.sqlite`,
//! 0600) only when complete. GeoNames republishes these files daily, so like
//! the reference they cannot be pinned by size and digest; instead each
//! download has a size limit (`LIMITS`), the archive's member is
//! size-checked before it is unpacked, and the table must hold at least
//! `MIN_PLACES` rows. Only the parsed text is kept. `HAPPY_BOT_GEONAMES_MIRROR`
//! (a loopback `http://` address only) replaces the source for tests.
//!
//! `Places::near` answers lookups on the caller's thread: the towns within
//! `MAX_KM` (a latitude band from the index, then distance), nearest first,
//! cached per 0.01°. Everything here blocks; the index thread calls it.
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const SOURCE: &str = "https://download.geonames.org/export/dump";
const LIMITS: [(&str, u64); 3] = [
    ("cities1000.zip", 40_000_000),
    ("admin1CodesASCII.txt", 4_000_000),
    ("countryInfo.txt", 1_000_000),
];
const MAX_UNPACKED: u64 = 200_000_000;
const MIN_PLACES: usize = 1000;
const MAX_KM: f64 = 30.;
/// What `prepare` downloads, for the setup's wording.
const DOWNLOAD_MB: u32 = 11;

pub(super) fn database_path() -> PathBuf {
    let data = super::super::platform::data_root();
    super::super::platform::locations::feature_file(
        "photo_index",
        &data.join("features/place-names.sqlite"),
    )
}
pub(super) fn ready() -> bool {
    database_path().is_file()
}
fn source() -> (String, bool) {
    match std::env::var("HAPPY_BOT_GEONAMES_MIRROR") {
        Ok(m) if m.starts_with("http://") && happy_bot_core::loopback(&m) => {
            (m.trim_end_matches('/').to_owned(), true)
        }
        _ => (SOURCE.to_owned(), false),
    }
}
fn failed(why: impl std::fmt::Display) -> String {
    format!("Could not get place names from GeoNames: {why}")
}
fn fetch(name: &str, limit: u64, target: &Path, stop: &AtomicBool) -> Result<(), String> {
    let (base, mirror) = source();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .https_only(!mirror)
        .max_redirects(3)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(900)))
        .build()
        .into();
    let mut reply = agent.get(format!("{base}/{name}")).call().map_err(failed)?;
    if !reply.status().is_success() {
        return Err(failed(format!("HTTP {}", reply.status().as_u16())));
    }
    let mut body = reply.body_mut().with_config().limit(limit + 1).reader();
    let mut out = fs::File::create(target).map_err(failed)?;
    let (mut chunk, mut received) = (vec![0; 256 * 1024], 0u64);
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("Stopped.".into());
        }
        let n = body.read(&mut chunk).map_err(failed)?;
        if n == 0 {
            return Ok(());
        }
        received += n as u64;
        if received > limit {
            return Err(
                "The place names download was larger than expected. Try again later.".into(),
            );
        }
        out.write_all(&chunk[..n]).map_err(failed)?;
    }
}
/// Tab-separated rows with at least `columns` fields, comments skipped.
fn rows(text: &str, columns: usize) -> impl Iterator<Item = Vec<&str>> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.split('\t').collect::<Vec<_>>())
        .filter(move |p| p.len() >= columns)
}
/// Build the table from the three downloaded files; the number of places.
fn build(folder: &Path, target: &Path) -> Result<usize, String> {
    let read = |name: &str| fs::read_to_string(folder.join(name)).map_err(failed);
    let country_text = read("countryInfo.txt")?;
    let countries: HashMap<&str, &str> = rows(&country_text, 5).map(|p| (p[0], p[4])).collect();
    let region_text = read("admin1CodesASCII.txt")?;
    let regions: HashMap<&str, &str> = rows(&region_text, 2).map(|p| (p[0], p[1])).collect();
    let file = fs::File::open(folder.join("cities1000.zip")).map_err(failed)?;
    let mut archive = zip::ZipArchive::new(file).map_err(failed)?;
    let member = archive.by_name("cities1000.txt").map_err(failed)?;
    if member.size() > MAX_UNPACKED {
        return Err("The place names list was larger than expected. Try again later.".into());
    }
    let mut db = Connection::open(target).map_err(failed)?;
    db.execute(
        "CREATE TABLE places (lat REAL, lon REAL, name TEXT, region TEXT, country TEXT)",
        [],
    )
    .map_err(failed)?;
    let tx = db.transaction().map_err(failed)?;
    let mut count = 0;
    {
        let mut insert = tx
            .prepare("INSERT INTO places VALUES (?1, ?2, ?3, ?4, ?5)")
            .map_err(failed)?;
        for line in BufReader::new(member.take(MAX_UNPACKED)).lines() {
            let line = line.map_err(failed)?;
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 11 {
                continue;
            }
            let (Ok(lat), Ok(lon)) = (parts[4].parse::<f64>(), parts[5].parse::<f64>()) else {
                continue;
            };
            let region = regions
                .get(format!("{}.{}", parts[8], parts[10]).as_str())
                .copied()
                .unwrap_or_default();
            let country = countries.get(parts[8]).copied().unwrap_or(parts[8]);
            insert
                .execute(rusqlite::params![lat, lon, parts[1], region, country])
                .map_err(failed)?;
            count += 1;
        }
    }
    tx.execute("CREATE INDEX places_lat ON places(lat)", [])
        .map_err(failed)?;
    tx.commit().map_err(failed)?;
    Ok(count)
}
/// Download and build the place names once. `progress` gets each step;
/// `stop` aborts a download. The error is the reference's message.
pub(super) fn prepare(
    offline: bool,
    stop: &AtomicBool,
    progress: &dyn Fn(&str),
) -> Result<(), String> {
    if ready() {
        return Ok(());
    }
    if offline {
        return Err(format!(
            "Place names need a one-time {DOWNLOAD_MB} MB download from GeoNames, and Local only is on. Photos are still found by date, camera and folder."
        ));
    }
    let target = database_path();
    let parent = target.parent().ok_or_else(|| failed("no folder"))?;
    super::super::store::mkdir(parent).map_err(failed)?;
    let stage = tempfile::tempdir_in(parent).map_err(failed)?;
    for (name, limit) in LIMITS {
        progress(&format!("Downloading place names ({name})…"));
        fetch(name, limit, &stage.path().join(name), stop)?;
    }
    progress("Preparing place names…");
    let built = stage.path().join("places.sqlite");
    if build(stage.path(), &built)? < MIN_PLACES {
        return Err("The place names list from GeoNames was incomplete. Try again later.".into());
    }
    fs::set_permissions(&built, fs::Permissions::from_mode(0o600)).map_err(failed)?;
    fs::rename(&built, &target).map_err(failed)
}

fn km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let a = ((lat2 - lat1).to_radians() / 2.).sin().powi(2)
        + lat1.to_radians().cos()
            * lat2.to_radians().cos()
            * ((lon2 - lon1).to_radians() / 2.).sin().powi(2);
    12742. * a.sqrt().min(1.).asin()
}

/// Lookups in the prepared place names; not shared between threads.
pub(super) struct Places {
    db: Connection,
    cache: HashMap<(i64, i64), String>,
}
impl Places {
    pub fn open() -> Option<Self> {
        let db =
            Connection::open_with_flags(database_path(), OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        Some(Places {
            db,
            cache: HashMap::new(),
        })
    }
    /// "Town, Region, Country" nearest to the position within `MAX_KM`, or "".
    pub fn near(&mut self, lat: f64, lon: f64) -> String {
        let key = ((lat * 100.).round() as i64, (lon * 100.).round() as i64);
        if let Some(found) = self.cache.get(&key) {
            return found.clone();
        }
        let band = MAX_KM / 111.;
        let width = band / lat.to_radians().cos().max(0.01);
        let best = self
            .db
            .prepare_cached(
                "SELECT lat, lon, name, region, country FROM places WHERE lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4",
            )
            .and_then(|mut stmt| {
                let rows = stmt.query_map(
                    rusqlite::params![lat - band, lat + band, lon - width, lon + width],
                    |r| {
                        let parts: [Option<String>; 3] = [r.get(2)?, r.get(3)?, r.get(4)?];
                        Ok((km(lat, lon, r.get(0)?, r.get(1)?), parts))
                    },
                )?;
                Ok(rows
                    .flatten()
                    .min_by(|a, b| a.0.total_cmp(&b.0)))
            })
            .ok()
            .flatten();
        let named = best
            .filter(|(distance, _)| *distance <= MAX_KM)
            .map(|(_, parts)| {
                let mut seen: Vec<String> = Vec::new();
                for part in parts.into_iter().flatten() {
                    if !part.is_empty() && !seen.contains(&part) {
                        seen.push(part);
                    }
                }
                seen.join(", ")
            })
            .unwrap_or_default();
        self.cache.insert(key, named.clone());
        named
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    /// The reference test's fake GeoNames files.
    pub(in crate::session::photos) fn geonames(folder: &Path) {
        fs::write(
            folder.join("countryInfo.txt"),
            "#ISO\tISO3\tnum\tfips\tCountry\nFR\tFRA\t250\tFR\tFrance\nUS\tUSA\t840\tUS\tUnited States\n",
        )
        .unwrap();
        fs::write(
            folder.join("admin1CodesASCII.txt"),
            "FR.11\tÎle-de-France\tIle-de-France\t1\nUS.CA\tCalifornia\tCalifornia\t2\n",
        )
        .unwrap();
        fs::write(
            folder.join("cities1000.zip"),
            crate::session::photos::samples::cities(&[
                ("Paris", 48.85341, 2.3488, "FR", "11"),
                ("Versailles", 48.80359, 2.13424, "FR", "11"),
                ("Monterey", 36.60024, -121.89468, "US", "CA"),
            ]),
        )
        .unwrap();
    }
    #[test]
    fn the_nearest_town_within_reach_or_none() {
        let dir = tempfile::tempdir().unwrap();
        geonames(dir.path());
        let target = dir.path().join("places.sqlite");
        assert_eq!(build(dir.path(), &target).unwrap(), 3);
        let mut places = Places {
            db: Connection::open(&target).unwrap(),
            cache: HashMap::new(),
        };
        assert_eq!(places.near(48.8566, 2.3522), "Paris, Île-de-France, France");
        assert_eq!(
            places.near(48.80, 2.13),
            "Versailles, Île-de-France, France"
        );
        assert_eq!(
            places.near(36.6002, -121.8947),
            "Monterey, California, United States"
        );
        assert_eq!(places.near(10.0, 10.0), "", "far from every town");
    }
}
