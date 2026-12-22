//! Mount identification and the SSD read-speed check for chat model storage.
//!
//! `mount` reads `/proc/self/mountinfo` for the mount holding a path, and
//! `Mount::identity` names that volume by filesystem UUID when it has one, so
//! a scheduled feature move can tell whether the same drive is still present.
//!
//! `solid_state` asks sysfs whether the disks behind a folder rotate.
//!
//! `test` serves `POST /storage/ssds` like the reference `ssd_check.py`: it
//! lists mounted, writable volumes whose every backing disk is non-rotating
//! (from `lsblk`), skips system mounts unless the models already live there,
//! and measures each candidate's median speed over five passes of 2,048
//! direct 16 KiB reads of a fresh 64 MiB random file. The file is anonymous
//! and removed on close. No existing file is opened. One check runs at a
//! time through the `ssd` job, and it blocks a few seconds per drive on the
//! blocking pool.
use super::{
    Fault, Path, PathBuf, Result, Session, Value, checked, existing, folder, free, fs, json,
    platform,
};
use nix::unistd::{AccessFlags, access};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{FileExt, MetadataExt, OpenOptionsExt},
    },
    sync::Arc,
    time::Instant,
};

const SAMPLE: u64 = 64 * 1024 * 1024;
const BLOCK: usize = 16 * 1024;
const READS: usize = 2048;

fn solid(block: &Path, depth: u8) -> bool {
    if depth > 10 {
        return false;
    }
    let devices: Vec<_> = fs::read_dir(block.join("slaves"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|v| v.path())
        .collect();
    if !devices.is_empty() {
        return devices.iter().all(|p| solid(p, depth + 1));
    }
    let Some(dev) = fs::canonicalize(block).ok() else {
        return false;
    };
    let parent = if dev.join("partition").is_file() {
        dev.parent().unwrap_or(&dev)
    } else {
        &dev
    };
    if parent.starts_with("/sys/devices/virtual") {
        return false;
    }
    fs::read_to_string(parent.join("queue/rotational")).is_ok_and(|s| s.trim() == "0")
}
/// Whether every block device backing `dir` is non-rotating. Reads sysfs only.
pub(in crate::session) fn solid_state(dir: &Path) -> bool {
    let Ok(meta) = dir.metadata() else {
        return false;
    };
    let id = meta.dev();
    let path = format!(
        "/sys/dev/block/{}:{}",
        nix::sys::stat::major(id),
        nix::sys::stat::minor(id)
    );
    solid(Path::new(&path), 0)
}

pub(super) struct Mount {
    pub dir: PathBuf,
    pub kind: String,
    source: String,
}
impl Mount {
    /// Whether the backing block device reports itself as removable. A
    /// partition's sysfs folder sits inside its disk's, so `..` reaches it.
    pub fn removable(&self) -> bool {
        let Some(disk) = self
            .source
            .strip_prefix("/dev/")
            .filter(|v| !v.contains('/'))
        else {
            return false;
        };
        let path = Path::new("/sys/class/block").join(disk);
        [path.join("removable"), path.join("../removable")]
            .iter()
            .any(|p| fs::read_to_string(p).is_ok_and(|s| s.trim() == "1"))
    }
    /// A name for the volume that survives reboots and device renames.
    pub fn identity(&self) -> String {
        if self.source.starts_with("/dev/")
            && let Ok(device) = fs::canonicalize(&self.source)
        {
            for link in fs::read_dir("/dev/disk/by-uuid")
                .into_iter()
                .flatten()
                .flatten()
            {
                if link.path().canonicalize().is_ok_and(|p| p == device) {
                    return format!("uuid:{}", link.file_name().to_string_lossy());
                }
            }
        }
        format!("{}:{}", self.kind, self.source)
    }
}
fn unescape(field: &str) -> String {
    field
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}
/// The innermost mount containing `dir`.
pub(super) fn mount(dir: &Path) -> Mount {
    let mut chosen = Mount {
        dir: "/".into(),
        kind: String::new(),
        source: String::new(),
    };
    let data = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    for line in data.lines() {
        let Some((info, rest)) = line.split_once(" - ") else {
            continue;
        };
        let Some(point) = info.split_ascii_whitespace().nth(4) else {
            continue;
        };
        let p = PathBuf::from(unescape(point));
        if p.as_os_str().len() >= chosen.dir.as_os_str().len() && dir.starts_with(&p) {
            let mut cols = rest.split_ascii_whitespace();
            chosen = Mount {
                dir: p,
                kind: cols.next().unwrap_or_default().into(),
                source: cols.next().unwrap_or_default().into(),
            };
        }
    }
    chosen
}
/// All mount points, for refusing to move a tree containing another volume.
pub(super) fn mount_points() -> Vec<PathBuf> {
    fs::read_to_string("/proc/self/mountinfo")
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_ascii_whitespace().nth(4))
        .map(|p| PathBuf::from(unescape(p)))
        .collect()
}
pub(super) fn writable(dir: &Path) -> bool {
    access(dir, AccessFlags::W_OK | AccessFlags::X_OK).is_ok()
}

#[repr(align(4096))]
struct Block([u8; BLOCK]);

/// Median random-read rate in MB/s of an anonymous sample file in `dir`.
fn speed(dir: &Path) -> io::Result<f64> {
    let mut file = tempfile::tempfile_in(dir)?;
    let mut chunk = vec![0u8; 1024 * 1024];
    for _ in 0..SAMPLE / chunk.len() as u64 {
        getrandom::fill(&mut chunk).map_err(|_| io::Error::other("No entropy"))?;
        file.write_all(&chunk)?;
    }
    file.sync_all()?;
    let src = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_DIRECT)
        .open(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    let blocks = (SAMPLE / BLOCK as u64) as usize;
    let mut order: Vec<usize> = (0..blocks).collect();
    let mut block = Box::new(Block([0; BLOCK]));
    let mut seed = 42u64;
    let mut samples = [0f64; 5];
    for sample in &mut samples {
        // A partial Fisher-Yates shuffle picks distinct blocks, like random.sample.
        for i in 0..READS {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let j = i + (seed >> 33) as usize % (blocks - i);
            order.swap(i, j);
        }
        let start = Instant::now();
        for index in &order[..READS] {
            src.read_exact_at(&mut block.0, (*index * BLOCK) as u64)?;
        }
        *sample = (READS * BLOCK) as f64 / start.elapsed().as_secs_f64() / 1e6;
    }
    samples.sort_by(f64::total_cmp);
    Ok((samples[2] * 10.).round() / 10.)
}

/// Mount point to (volume name, backing disks).
type Volumes = BTreeMap<String, (String, BTreeSet<String>)>;
const SYSTEM: [&str; 7] = ["/boot", "/efi", "/tmp", "/var", "/root", "/usr", "/opt"];
fn visit(node: &Value, disk: &str, here: &Path, volumes: &mut Volumes) {
    if let Some(name) = node["name"].as_str() {
        for p in node["mountpoints"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|p| p.starts_with('/'))
        {
            let path = Path::new(p);
            if path != here && SYSTEM.iter().any(|root| path.starts_with(root)) {
                continue;
            }
            volumes
                .entry(p.into())
                .or_insert_with(|| (name.into(), BTreeSet::new()))
                .1
                .insert(disk.into());
        }
    }
    for child in node["children"].as_array().into_iter().flatten() {
        visit(child, disk, here, volumes)
    }
}
fn benchmark(s: &Session, devices: &Value) -> Result {
    let settings = s.settings();
    let c = &settings.value;
    let current = folder(c, "models");
    let current = existing(&current);
    let here = mount(current).dir;
    let home = platform::home();
    let primary = mount(&home).dir;
    let mut ssds = BTreeMap::new();
    let mut volumes = Volumes::new();
    for d in devices["blockdevices"].as_array().into_iter().flatten() {
        let Some(name) = d["name"]
            .as_str()
            .filter(|n| !n.starts_with("ram") && !n.starts_with("zram"))
        else {
            continue;
        };
        if d["type"] != "disk" {
            continue;
        }
        if d["rota"] == false {
            ssds.insert(
                name.to_string(),
                d["model"].as_str().unwrap_or(name).trim().to_string(),
            );
        }
        visit(d, name, &here, &mut volumes)
    }
    let mut all: Vec<_> = volumes.into_iter().collect();
    all.sort_by_key(|v| (Path::new(&v.0) != here, v.0.clone()));
    let mut seen = BTreeSet::new();
    let mut included = BTreeSet::new();
    let mut rows = vec![];
    for (point, (name, disks)) in all {
        if !disks.iter().all(|id| ssds.contains_key(id)) {
            continue;
        }
        let p = Path::new(&point);
        let active = p == here;
        let dir = if active {
            current
        } else if p == primary {
            &home
        } else {
            p
        };
        if !writable(dir) {
            continue;
        }
        let target = dir.join(format!("HappyBot-{}", platform::uid()));
        let path = target.to_str().unwrap_or_default();
        if !active && (target.is_symlink() || checked(c, "models", path).is_err()) {
            continue;
        }
        if !seen.insert(name) {
            continue;
        }
        let label = disks
            .iter()
            .map(|d| ssds[d].as_str())
            .collect::<Vec<_>>()
            .join(" + ");
        included.extend(disks);
        let bytes = free(dir);
        let mut row = json!({"name":label,"mount":point,"current":active,"free":bytes,
            "folder":if active {""} else {path}});
        if bytes < SAMPLE {
            row["problem"] = "Too little space for the speed test".into()
        } else if let Ok(rate) = speed(dir) {
            row["mbps"] = rate.into()
        } else {
            row["problem"] = "Direct read test unavailable".into()
        }
        rows.push(row)
    }
    for (name, label) in ssds {
        if !included.contains(&name) {
            rows.push(json!({"name":label,"mount":"","problem":"No writable mounted volume"}))
        }
    }
    rows.sort_by(|a, b| {
        let rate = |v: &Value| v["mbps"].as_f64().unwrap_or(0.);
        rate(b)
            .total_cmp(&rate(a))
            .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
    });
    if let Some(row) = rows.first_mut().filter(|v| v["mbps"].is_number()) {
        row["recommended"] = true.into()
    }
    Ok(json!({"ok":true,"drives":rows}))
}
pub(super) async fn test(s: Arc<Session>) -> Result {
    let job = s
        .jobs
        .start("ssd", &[], json!({}))
        .map_err(|_| Fault::invalid("A drive check is already running."))?;
    let data = super::super::process::text(
        "lsblk",
        &["--json", "-o", "NAME,TYPE,MODEL,ROTA,MOUNTPOINTS"],
    )
    .await
    .map_err(|_| Fault::invalid("Could not identify SSDs."))?;
    let devices =
        serde_json::from_str(&data).map_err(|_| Fault::invalid("Could not identify SSDs."))?;
    // Several drives can take longer than the shared 30 s blocking budget.
    tokio::task::spawn_blocking(move || {
        let result = benchmark(&s, &devices);
        job.finish(result.clone());
        result
    })
    .await
    .map_err(|_| Fault::invalid("The drive check stopped unexpectedly."))?
}
