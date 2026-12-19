use super::super::{process, store};
use super::{name, number, paths, text};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    env, fs,
    path::Path,
    time::Instant,
};

pub(super) fn memory() -> Value {
    let info = text("/proc/meminfo");
    let fields: HashMap<_, _> = info
        .lines()
        .filter_map(|line| {
            let (key, rest) = line.split_once(':')?;
            let size = rest.split_whitespace().next()?.parse::<u64>().ok()?;
            Some((key, size.saturating_mul(1024)))
        })
        .collect();
    let bytes = |key: &str| fields.get(key).copied().unwrap_or_default();
    let total = bytes("MemTotal");
    let swap = bytes("SwapTotal");
    json!({"total":total,"used":total.saturating_sub(bytes("MemAvailable")),"swap_total":swap,"swap_used":swap.saturating_sub(bytes("SwapFree"))})
}
fn cpu(text: &str) -> Option<(u64, u64)> {
    let parts = text
        .lines()
        .find_map(|l| l.strip_prefix("cpu "))?
        .split_whitespace()
        .take(8)
        .map(str::parse::<u64>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    Some((
        *parts.get(3)? + parts.get(4).copied().unwrap_or_default(),
        parts.into_iter().sum(),
    ))
}
fn interface(ipv4: &str, ipv6: &str) -> String {
    let routes = ipv4.lines().filter_map(|line| {
        let f: Vec<_> = line.split_whitespace().collect();
        if f.len() < 7
            || f[0] == "lo"
            || f[1] != "00000000"
            || u32::from_str_radix(f[3], 16).ok()? & 1 == 0
        {
            return None;
        }
        Some((f[6].parse::<u32>().ok()?, f[0]))
    });
    let v6 = ipv6.lines().filter_map(|line| {
        let f: Vec<_> = line.split_whitespace().collect();
        if f.len() < 10
            || f[9] == "lo"
            || f[0] != "00000000000000000000000000000000"
            || f[1] != "00"
            || u32::from_str_radix(f[8], 16).ok()? & 1 == 0
        {
            return None;
        }
        Some((u32::from_str_radix(f[5], 16).ok()?, f[9]))
    });
    routes
        .min()
        .or_else(|| v6.min())
        .map_or_else(String::new, |p| p.1.into())
}
fn cpu_sensor(health: &Value) -> Option<&Value> {
    health["sensors"]
        .as_array()?
        .iter()
        .filter(|v| v["value"].is_number() && v["unit"] == "°C")
        .filter_map(|row| {
            let id = row["id"].as_str()?;
            let label = row["label"].as_str()?.to_lowercase();
            let device = row["device"].as_str()?.to_lowercase();
            let known = [
                "k10temp",
                "zenpower",
                "coretemp",
                "cpu-thermal",
                "cpu_thermal",
                "soc_thermal",
            ]
            .contains(&device.as_str());
            let labelled = ["tctl", "tdie", "package id ", "cpu"]
                .iter()
                .any(|p| label.starts_with(p));
            let zone = id.starts_with("thermal:")
                && (device.starts_with("cpu") || device.starts_with("x86_pkg_temp"));
            if !known && !labelled && !zone {
                return None;
            }
            let limit = row["high"].is_number() || row["critical"].is_number();
            Some(((zone, !limit, !known, label != "tdie", !labelled), row))
        })
        .min_by_key(|v| v.0)
        .map(|v| v.1)
}
fn pressure() -> Option<bool> {
    text("/proc/pressure/memory")
        .lines()
        .find_map(|l| l.strip_prefix("some "))?
        .split_whitespace()
        .find_map(|p| p.strip_prefix("avg10=")?.parse::<f64>().ok())
        .map(|n| n >= 10.)
}
#[derive(Default)]
pub(super) struct History {
    pub health: Value,
    clock: Option<Instant>,
    last_cpu: Option<(u64, u64)>,
    interface: String,
    usage: [Option<i64>; 2],
    samples: VecDeque<Value>,
    hardware: VecDeque<Value>,
    machines: Option<Instant>,
    counters: BTreeMap<String, u64>,
}
impl History {
    pub fn record(&mut self, health: Value) {
        let now = Instant::now();
        let elapsed = self
            .clock
            .replace(now)
            .map(|p| now.duration_since(p).as_secs_f64())
            .unwrap_or_default();
        if elapsed > 5. {
            self.samples.clear();
            self.last_cpu = None;
            self.usage = [None, None]
        }
        self.health = health;
        let times = cpu(&text("/proc/stat"));
        let load = self
            .last_cpu
            .zip(times)
            .filter(|((idle, total), (i, t))| i >= idle && t > total)
            .map(|((idle, total), (i, t))| {
                (100. - 100. * (i - idle) as f64 / (t - total) as f64).clamp(0., 100.)
            });
        self.last_cpu = times;
        let net = interface(&text("/proc/net/route"), &text("/proc/net/ipv6_route"));
        if self.interface != net {
            self.usage = [None, None];
            self.interface = net
        }
        let netdir = Path::new("/sys/class/net")
            .join(&self.interface)
            .join("statistics");
        let mut rates = [None, None];
        for (index, key) in ["rx_bytes", "tx_bytes"].iter().enumerate() {
            let n = number(netdir.join(key));
            if elapsed > 0.
                && let Some((new, old)) = n.zip(self.usage[index])
                && new >= old
            {
                rates[index] = Some((new - old) as f64 / elapsed)
            }
            self.usage[index] = n;
        }
        let mem = memory();
        let used = mem["used"]
            .as_f64()
            .zip(mem["total"].as_f64())
            .filter(|(_, n)| *n > 0.)
            .map(|(u, t)| 100. * u / t);
        let sensor = cpu_sensor(&self.health).unwrap_or(&Value::Null);
        let threshold = sensor["high"]
            .as_f64()
            .or_else(|| sensor["critical"].as_f64());
        self.samples.push_back(json!({"time":store::now(),"cpu":load,"temp":sensor["value"],"high":threshold,"sensor":sensor["display_name"],"memory":used,
            "pressure":pressure(),"receive":rates[0],"send":rates[1]}));
        if self.samples.len() > 300 {
            self.samples.pop_front();
        }
    }
    pub fn current(&self) -> &Value {
        self.samples.back().unwrap_or(&Value::Null)
    }
    fn series(&mut self, gpus: &[Value], counters: BTreeMap<String, u64>) -> Value {
        let now = Instant::now();
        let elapsed = self
            .machines
            .map(|p| now.duration_since(p).as_secs_f64())
            .unwrap_or(f64::INFINITY);
        if elapsed >= 0.75 {
            if elapsed > 5. {
                self.hardware.clear();
                self.counters.clear()
            }
            let rates = counters
                .iter()
                .filter_map(|(key, n)| {
                    Some((
                        key.clone(),
                        n.checked_sub(*self.counters.get(key)?)? as f64 / elapsed,
                    ))
                })
                .collect::<BTreeMap<_, _>>();
            let total = (!rates.is_empty()).then(|| rates.values().sum::<f64>());
            let loads = gpus
                .iter()
                .filter_map(|g| Some((g["id"].as_str()?, &g["busy_percent"])))
                .collect::<BTreeMap<_, _>>();
            self.hardware
                .push_back(json!({"time":store::now(),"disk":total,"gpu":loads,"rates":rates}));
            if self.hardware.len() > 300 {
                self.hardware.pop_front();
            }
            self.counters = counters;
            self.machines = Some(now);
        }
        let series = |name: &str, items: &VecDeque<Value>| {
            items.iter().map(|v| v[name].clone()).collect::<Vec<_>>()
        };
        let mut result = json!({"times":series("time",&self.samples),"hardware_times":series("time",&self.hardware),"disk":series("disk",&self.hardware),"gpu":{},"disk_by_device":{}});
        for k in ["cpu", "temp", "memory", "receive", "send"] {
            result[k] = json!(series(k, &self.samples))
        }
        for device in self.counters.keys() {
            result["disk_by_device"][device] = json!(
                self.hardware
                    .iter()
                    .map(|v| &v["rates"][device])
                    .collect::<Vec<_>>()
            )
        }
        for id in gpus.iter().filter_map(|v| v["id"].as_str()) {
            result["gpu"][id] = json!(
                self.hardware
                    .iter()
                    .map(|v| &v["gpu"][id])
                    .collect::<Vec<_>>()
            )
        }
        result
    }
}

pub(super) fn battery() -> Value {
    for dir in paths("/sys/class/power_supply", "") {
        if text(dir.join("type")) != "Battery"
            || text(dir.join("scope")) == "Device"
            || number(dir.join("present")) == Some(0)
        {
            continue;
        }
        let Some(percent) = number(dir.join("capacity")).filter(|v| (0..=100).contains(v)) else {
            continue;
        };
        let status = text(dir.join("status"));
        let hours = number(dir.join("energy_now"))
            .zip(number(dir.join("power_now")))
            .filter(|(_, p)| *p > 0)
            .map(|(n, p)| {
                let left = if status == "Charging" {
                    number(dir.join("energy_full")).map_or(n, |cap| cap - n)
                } else {
                    n
                };
                (left.max(0) as f64 * 10. / p as f64).round() / 10.
            });
        return json!({"percent":percent,"status":status,"hours_left":hours});
    }
    Value::Null
}
pub(super) fn os() -> Value {
    let release = text("/etc/os-release");
    let vars: HashMap<_, _> = release
        .lines()
        .filter_map(|v| v.split_once('='))
        .map(|(key, v)| (key, v.trim_matches(['"', '\''])))
        .collect();
    let get = |k: &str| vars.get(k).copied().unwrap_or_default();
    let logo = match (get("LOGO"), get("ID")) {
        ("", "") => String::new(),
        ("", id) => format!("distributor-logo-{id}"),
        (logo, _) => logo.to_owned(),
    };
    json!({"name":vars.get("PRETTY_NAME").copied().or_else(||vars.get("NAME").copied()).unwrap_or("Linux"),
        "logo":logo,"version":vars.get("VERSION").copied().unwrap_or_else(||get("VERSION_ID")),
        "kernel":text("/proc/sys/kernel/osrelease"),"architecture":env::consts::ARCH,
        "desktop":env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().replace(':'," · "),"session":env::var("XDG_SESSION_TYPE").unwrap_or_default()})
}
fn inventory(gpus: &[Value]) -> Value {
    let dmi = Path::new("/sys/class/dmi/id");
    let mut drives = Vec::new();
    for block in paths("/sys/block", "") {
        let dev = block.join("device");
        if !dev.exists() || name(&block).starts_with("sr") {
            continue;
        }
        let Some(size) = number(block.join("size")).filter(|s| *s > 0) else {
            continue;
        };
        let mut model = text(dev.join("model"));
        if model.is_empty() {
            model = text(dev.join("name"))
        }
        drives.push(json!({"device":format!("/dev/{}",name(&block)),"model":model,"total":size.saturating_mul(512),"rotational":number(block.join("queue/rotational"))}))
    }
    json!({"manufacturer":text(dmi.join("sys_vendor")),"model":text(dmi.join("product_name")),"board":text(dmi.join("board_name")),
        "firmware":text(dmi.join("bios_version")),"drives":drives,"graphics":gpus.iter().map(|v|&v["name"]).collect::<Vec<_>>()})
}
/// The name people know a GPU by, as the reference `_gpu_name` derives it:
/// "Strix Halo [Radeon Graphics / Radeon 8050S Graphics / Radeon 8060S
/// Graphics]" becomes "Radeon 8060S Graphics", the last bracketed name.
fn marketed(device: &str) -> String {
    let name = match device
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'))
    {
        Some((inside, _)) => inside.rsplit('/').next().unwrap_or_default().trim(),
        None => device.trim(),
    };
    if name.is_empty() { "Graphics" } else { name }.to_owned()
}
pub(in super::super) async fn graphics() -> Vec<Value> {
    let mut found = Vec::new();
    for card in paths("/sys/class/drm", "card") {
        let id = name(&card);
        if id[4..].parse::<u32>().is_err() {
            continue;
        }
        let dev = card.join("device");
        if !dev.is_dir() {
            continue;
        }
        let driver = fs::canonicalize(dev.join("driver"))
            .map(|p| name(&p))
            .unwrap_or_default();
        if driver == "nvidia" && super::platform::files::program("nvidia-smi").is_some() {
            continue;
        }
        let temperature = paths(dev.join("hwmon"), "hwmon")
            .iter()
            .find_map(|dir| number(dir.join("temp1_input")))
            .map(|v| v as f64 / 1000.);
        let mut device = String::new();
        if let Ok(dir) = fs::canonicalize(&dev)
            && let Ok(pci) = process::text("lspci", &["-mm", "-s", &name(&dir)]).await
        {
            // `lspci -mm` quotes its fields: class, vendor, device, ...
            device = pci.split('"').nth(5).unwrap_or_default().to_owned();
        }
        let model = marketed(&device);
        found.push(json!({"id":format!("drm:{id}"),"name":model,"driver":driver,"temp_c":temperature,"busy_percent":number(dev.join("gpu_busy_percent")),
            "memory_total":number(dev.join("mem_info_vram_total")),"memory_used":number(dev.join("mem_info_vram_used")),
            "shared_total":number(dev.join("mem_info_gtt_total")),"shared_used":number(dev.join("mem_info_gtt_used"))}))
    }
    if let Ok(output)=process::text("nvidia-smi",&["--query-gpu=uuid,name,utilization.gpu,temperature.gpu,memory.used,memory.total,compute_cap,driver_version","--format=csv,noheader,nounits"]).await{
        for line in output.lines(){
            let p:Vec<_>=line.split(',').map(str::trim).collect();
            if p.len()!=8{continue}
            let num=|i:usize|p[i].parse::<f64>().ok();
            found.push(json!({"id":p[0],"name":p[1],"driver":"nvidia","temp_c":num(3),"busy_percent":num(2),
                "memory_used":num(4).map(|n|n*1048576.),"memory_total":num(5).map(|n|n*1048576.),"shared_total":null,"shared_used":null,
                "compute_cap":p[6],"driver_version":p[7]}))
        }
    }
    found
}

fn usage(mount: &str) -> Option<(u64, u64)> {
    let stat = nix::sys::statvfs::statvfs(mount).ok()?;
    let size = u64::from(stat.fragment_size() as u32);
    let total = stat.blocks().saturating_mul(size);
    let free = stat.blocks_free().saturating_mul(size);
    Some((total, total.saturating_sub(free)))
}
fn datasets(pool: &str, device: &str) -> Option<u64> {
    for obj in paths(Path::new("/proc/spl/kstat/zfs").join(pool), "objset-") {
        let data = text(obj);
        let fields = data
            .lines()
            .filter_map(|l| {
                let mut p = l.split_whitespace();
                Some((p.next()?, p.nth(1)?))
            })
            .collect::<HashMap<_, _>>();
        if fields.get("dataset_name") == Some(&device) {
            return Some(
                fields.get("nread")?.parse::<u64>().ok()?.saturating_add(
                    fields
                        .get("nwritten")
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or_default(),
                ),
            );
        }
    }
    None
}
pub(super) fn disks() -> (Vec<Value>, BTreeMap<String, u64>) {
    let mut disks = Vec::new();
    let mut seen = HashSet::new();
    let mut devices = HashMap::new();
    let mut counters = BTreeMap::new();
    let labels: HashMap<_, _> = paths("/dev/disk/by-label", "")
        .iter()
        .filter_map(|f| Some((fs::canonicalize(f).ok()?, name(f).replace("\\x20", " "))))
        .collect();
    let mounts = text("/proc/mounts");
    for line in mounts.lines() {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        if fields.len() < 3
            || !matches!(
                fields[2],
                "ext2"
                    | "ext3"
                    | "ext4"
                    | "btrfs"
                    | "xfs"
                    | "f2fs"
                    | "vfat"
                    | "exfat"
                    | "ntfs"
                    | "ntfs3"
                    | "zfs"
                    | "bcachefs"
            )
        {
            continue;
        }
        let device = fields[0];
        let mount = fields[1].replace("\\040", " ").replace("\\134", "\\");
        let filesystem = fields[2];
        if seen.contains(device) || !device.starts_with("/dev/") && filesystem != "zfs" {
            continue;
        }
        let Some((total, used)) = usage(&mount) else {
            continue;
        };
        seen.insert(device);
        let (label, model, raid) = if filesystem == "zfs" {
            let pool = device.split('/').next().unwrap_or_default();
            if let Some(n) = datasets(pool, device) {
                counters.insert(device.to_owned(), n);
            }
            let state = text(Path::new("/proc/spl/kstat/zfs").join(pool).join("state"));
            (
                pool.to_owned(),
                if state.is_empty() {
                    "ZFS".into()
                } else {
                    format!("ZFS · {state}")
                },
                String::new(),
            )
        } else {
            let Ok(dev) = fs::canonicalize(device) else {
                continue;
            };
            let id = name(&dev);
            let Ok(block) = fs::canonicalize(Path::new("/sys/class/block").join(&id)) else {
                continue;
            };
            devices.insert(id, device);
            let parent = if block.join("partition").exists() {
                block.parent().unwrap_or(&block)
            } else {
                &block
            };
            let mut model = text(parent.join("device/model"));
            if model.is_empty() {
                model = text(parent.join("device/name"))
            }
            (
                labels.get(&dev).cloned().unwrap_or_default(),
                model,
                text(parent.join("md/level")),
            )
        };
        disks.push(json!({"device":device,"mount":mount,"filesystem":filesystem,"total":total,"used":used,"label":label,"model":model,"raid":raid}));
    }
    for line in text("/proc/diskstats").lines() {
        let f = line.split_whitespace().collect::<Vec<_>>();
        if f.len() >= 10
            && let Some(&dev) = devices.get(f[2])
            && let (Ok(r), Ok(w)) = (f[5].parse::<u64>(), f[9].parse::<u64>())
        {
            counters.insert(dev.to_owned(), r.saturating_add(w).saturating_mul(512));
        }
    }
    (disks, counters)
}

pub(super) fn model(cpu: &str) -> &str {
    cpu.lines()
        .filter_map(|v| v.split_once(':'))
        .find_map(|(k, v)| (k.trim() == "model name").then_some(v.trim()))
        .unwrap_or_default()
}
async fn last_restart() -> &'static str {
    static RESTART: tokio::sync::OnceCell<&'static str> = tokio::sync::OnceCell::const_new();
    RESTART
        .get_or_init(|| async {
            if let Ok(mut cmd) = process::command("journalctl")
                && let Ok(out) = process::run(
                    cmd.env("LC_ALL", "C").args([
                        "--boot=-1",
                        "--lines=160",
                        "--output=cat",
                        "--no-pager",
                        "--quiet",
                        "_PID=1",
                        "+",
                        "_SYSTEMD_UNIT=systemd-logind.service",
                        "+",
                        "_TRANSPORT=kernel",
                    ]),
                    &[],
                    512 * 1024,
                    1,
                )
                .await
                && out.success
            {
                for line in String::from_utf8_lossy(&out.stdout)
                    .to_lowercase()
                    .lines()
                    .rev()
                {
                    if line.contains("kernel panic - not syncing:") {
                        return "kernel_panic";
                    }
                    if line.starts_with("reboot: restarting system")
                        || line.starts_with("reboot: system restart")
                        || matches!(
                            line,
                            "restarting system."
                                | "reached target reboot."
                                | "reached target system reboot."
                                | "the system will reboot now!"
                                | "the system is rebooting."
                                | "rebooting."
                        )
                    {
                        return "reboot";
                    }
                    if line.starts_with("reboot: power down")
                        || matches!(
                            line,
                            "powering off."
                                | "reached target power-off."
                                | "reached target system power off."
                                | "the system will power off now!"
                                | "the system is powering down."
                        )
                    {
                        return "poweroff";
                    }
                }
            }
            "unknown"
        })
        .await
}
pub(super) async fn overview(s: std::sync::Arc<super::Session>) -> super::Result {
    let (gpus, restart) = tokio::join!(graphics(), last_restart());
    super::api::blocking(move||{
        let (disks,counters)=disks();
        let load=text("/proc/loadavg").split_whitespace().take(3).filter_map(|n|n.parse::<f64>().ok()).collect::<Vec<_>>();
        let uptime=text("/proc/uptime").split_whitespace().next().and_then(|v|v.parse::<f64>().ok());
        let cpu=text("/proc/cpuinfo");
        let mut history=s.monitor.samples.lock().map_err(|_|store::storage())?;
        if !history.health.is_object(){
            let rows=super::health::sensors(Path::new("/sys"),&cpu);
            let (health,_)=super::health::Alerts::default().observe(rows,vec![],&s.settings().value.ui,0.,store::now());
            history.record(health)
        }
        let graphs=history.series(&gpus,counters);
        let latest=history.current().clone();
        let health=history.health.clone();
        let net=history.interface.clone();
        drop(history);
        Ok(json!({"ok":true,"cpu":{"model":model(&cpu),"cores":super::cores(),"load":load,"percent":latest["cpu"],"temp_c":latest["temp"],"high_c":latest["high"],"sensor":latest["sensor"]},
            "memory":memory(),"os":os(),"hardware":inventory(&gpus),"gpus":gpus,"disks":disks,"network":{"interface":net,"receive_bps":latest["receive"],"send_bps":latest["send"]},
            "battery":battery(),"uptime_seconds":uptime,"last_restart":restart,"history":graphs,"health":health}))
    }).await
}

#[cfg(test)]
mod gpu_names {
    #[test]
    fn marketing_name_like_the_reference() {
        use super::marketed;
        assert_eq!(
            marketed(
                "Strix Halo [Radeon Graphics / Radeon 8050S Graphics / Radeon 8060S Graphics]"
            ),
            "Radeon 8060S Graphics"
        );
        assert_eq!(marketed("GA102 [GeForce RTX 3090]"), "GeForce RTX 3090");
        assert_eq!(marketed("Some GPU"), "Some GPU");
        assert_eq!(marketed(""), "Graphics");
    }
}
