//! Reviewed, hardware-specific choices. Refresh only reads bounded public
//! metadata from fixed publishers, never a locally supplied mirror or script.
//!
//! `feeds/starter_models.json` is the bundled list and also the published copy
//! that installed builds read from the project's main branch (`FEED`), so that
//! file must keep its path.
use super::super::{api, engine, store, system};
use super::{Fault, Result, Session, installed, network, platform, starter};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::Duration,
};
use tokio::sync::Mutex;

const GIB: f64 = 1073741824.;
const FEED: &str =
    "https://raw.githubusercontent.com/Dragonswithin/happy-bot-rust/main/feeds/starter_models.json";
static BUNDLED: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../feeds/starter_models.json")).unwrap()
});
static LOCK: Mutex<()> = Mutex::const_new(());
fn invalid() -> Fault {
    Fault::failed("The published recommendations could not be verified. Using the last good copy.")
}
fn checked(v: &Value) -> Result<&[Value]> {
    static TAG: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new("^[a-z0-9][a-z0-9._-]{0,63}:[a-zA-Z0-9][a-zA-Z0-9._-]{0,63}$").unwrap()
    });
    let list = v["models"]
        .as_array()
        .filter(|v| (1..=128).contains(&v.len()))
        .ok_or_else(invalid)?;
    if v["schema"] != 1 || v["revision"].as_u64().is_none() {
        return Err(invalid());
    }
    let mut ids = BTreeSet::new();
    for item in list {
        let model = item["model"].as_str().ok_or_else(invalid)?;
        if !TAG.is_match(model)
            || !ids.insert(model)
            || !item["vision"].is_boolean()
            || item["cpu_threads"].as_u64().is_none_or(|n| n > 256)
            || [("download_gb", 1024.), ("memory_gib", 2048.)]
                .iter()
                .any(|(k, max)| item[*k].as_f64().is_none_or(|n| n <= 0. || n > *max))
            || ["ssd_offload", "harder_questions"]
                .iter()
                .any(|k| item.get(*k).is_some_and(|v| !v.is_boolean()))
            || item.get("everyday_rocm_target").is_some_and(|t| {
                t.as_str().is_none_or(|s| {
                    !(5..=6).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_digit())
                })
            })
        {
            return Err(invalid());
        }
    }
    Ok(list)
}
fn path() -> PathBuf {
    platform::runtime_root().join("starter-catalog.json")
}
fn read() -> Value {
    let cached = store::json(&path(), Value::Null).unwrap_or_default();
    if checked(&cached).is_ok()
        && cached["revision"].as_u64() >= BUNDLED["revision"].as_u64()
        && ["checked_at", "attempted_at"].iter().all(|k| {
            cached[*k]
                .as_u64()
                .is_some_and(|v| v <= store::now() as u64)
        })
    {
        return cached;
    }
    let mut state = BUNDLED.clone();
    state["source"] = "bundled".into();
    state["checked_at"] = 0.into();
    state["attempted_at"] = 0.into();
    state
}
fn due(state: &Value) -> bool {
    let now = store::now();
    now - state["checked_at"].as_f64().unwrap_or(0.) >= 86400.
        && now - state["attempted_at"].as_f64().unwrap_or(0.) >= 3600.
}
async fn fetch(url: &str) -> Result<Option<Value>> {
    let u = network::endpoint(url)?;
    let reply = network::client(&u, Duration::from_secs(4))?
        .get(u)
        .header(
            "Accept",
            "application/json, application/vnd.docker.distribution.manifest.v2+json",
        )
        .send()
        .await
        .map_err(network::unreachable)?;
    if reply.status() == 404 {
        return Ok(None);
    }
    let bytes = network::read(reply, 65536).await?;
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| invalid())
}
async fn update(s: &Session, old: &Value) -> Result {
    let (doc, source) = match fetch(FEED).await? {
        Some(v) if v["revision"].as_u64() >= old["revision"].as_u64() => (v, "project"),
        Some(_) => return Err(invalid()),
        None => (old.clone(), "registry"),
    };
    let mut models = Vec::new();
    for group in checked(&doc)?.chunks(4) {
        if s.settings().value.agent.local_only {
            return Err(invalid());
        }
        let mut requests = Vec::new();
        for item in group {
            let (family, tag) = item["model"]
                .as_str()
                .and_then(|t| t.split_once(':'))
                .ok_or_else(invalid)?;
            let addr = format!("https://registry.ollama.ai/v2/library/{family}/manifests/{tag}");
            requests.push(tokio::spawn(async move { fetch(&addr).await }));
        }
        for (mut item, reply) in group.iter().cloned().zip(requests) {
            let Some(v) = reply.await.map_err(|_| invalid())?? else {
                continue;
            };
            let layers = v["layers"]
                .as_array()
                .filter(|l| !l.is_empty())
                .ok_or_else(invalid)?;
            let size = layers
                .iter()
                .try_fold(0u64, |sum, x| sum.checked_add(x["size"].as_u64()?))
                .ok_or_else(invalid)?;
            item["download_gb"] = ((size as f64 / 1e8).round() / 10.).into();
            models.push(item)
        }
    }
    let out = json!({"schema":1,"revision":doc["revision"],"source":source,"models":models,"feature_thresholds":doc["feature_thresholds"],"checked_at":store::now() as u64});
    checked(&out)?;
    Ok(out)
}
async fn refresh(s: &Session, force: bool) -> Result<()> {
    let _lock = LOCK.lock().await;
    if s.settings().value.agent.local_only {
        return Err(Fault::new(
            "local_only",
            "Online recommendation updates are disabled by Local Only.",
        ));
    }
    let state = read();
    if !force && !due(&state) {
        return Ok(());
    }
    let mut next = match tokio::time::timeout(Duration::from_secs(24), update(s, &state)).await {
        Ok(Ok(v)) => v,
        _ => {
            let mut v = state;
            v["update_failed"] = true.into();
            v
        }
    };
    next["attempted_at"] = (store::now() as u64).into();
    store::save(&path(), &next)
}
type Node = BTreeMap<String, String>;
fn kfd(v: &Value, sys: &Path) -> Node {
    let Some(card) = v["id"]
        .as_str()
        .and_then(|s| s.strip_prefix("drm:card"))
        .and_then(|id| id.parse::<u32>().ok())
    else {
        return Node::new();
    };
    let drm = sys.join(format!("class/drm/card{card}/device/drm"));
    for n in fs::read_dir(sys.join("class/kfd/kfd/topology/nodes"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let text = fs::read_to_string(n.path().join("properties")).unwrap_or_default();
        let fields: Node = text
            .lines()
            .filter_map(|l| {
                let (k, v) = l.split_once(' ')?;
                Some((k.to_owned(), v.trim().to_owned()))
            })
            .collect();
        if fields
            .get("drm_render_minor")
            .and_then(|k| k.parse::<u32>().ok())
            .is_some_and(|m| drm.join(format!("renderD{m}")).exists())
        {
            return fields;
        }
    }
    Node::new()
}
#[derive(Default, Clone)]
struct Gpu {
    name: String,
    amd: bool,
    shared_total: bool,
    shared: bool,
    available: f64,
    free: f64,
    count: usize,
    target: String,
}
fn pool(devices: &[Value], available: f64, sys: &Path) -> Gpu {
    let mut best = Gpu::default();
    let mut groups: BTreeMap<&str, Vec<Gpu>> = BTreeMap::new();
    for dev in devices {
        let amd = dev["driver"] == "amdgpu";
        let nvidia = dev["driver"] == "nvidia";
        if amd
            && [
                "ROCR_VISIBLE_DEVICES",
                "HIP_VISIBLE_DEVICES",
                "GPU_DEVICE_ORDINAL",
            ]
            .iter()
            .any(|k| env::var_os(k).is_some())
        {
            continue;
        }
        if nvidia
            && env::var("CUDA_VISIBLE_DEVICES")
                .is_ok_and(|ids| !ids.split(',').any(|s| s.trim() == dev["id"]))
        {
            continue;
        }
        let fields = kfd(dev, sys);
        let value = |k: &str| fields.get(k).map_or("", String::as_str);
        let target = value("gfx_target_version");
        let rocm = amd
            && matches!(
                target,
                "90008"
                    | "90010"
                    | "90402"
                    | "90500"
                    | "100300"
                    | "110000"
                    | "110001"
                    | "110002"
                    | "110500"
                    | "110501"
                    | "120000"
                    | "120001"
            );
        let remaining = |k: &str| {
            dev[format!("{k}_total")]
                .as_f64()
                .zip(dev[format!("{k}_used")].as_f64())
                .map_or(0., |(a, b)| (a - b).max(0.))
        };
        let mut free = remaining("memory");
        let mut shared = 0f64;
        let mut backend = "";
        if rocm && value("local_mem_size") == "0" && dev["shared_used"].is_number() {
            shared = (available - 4. * GIB).max(0.).min(remaining("shared"));
            if value("simd_count").parse::<usize>().unwrap_or(0) < 64 {
                shared = shared.min(12. * GIB)
            }
        } else if rocm && value("local_mem_size").parse::<u64>().is_ok_and(|n| n > 0) {
            backend = "rocm"
        } else if nvidia {
            let cap = dev["compute_cap"]
                .as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.);
            let driver = dev["driver_version"]
                .as_str()
                .and_then(|s| s.split('.').next()?.parse::<u32>().ok())
                .unwrap_or(0);
            if cap >= 5. && driver >= if cap <= 6.2 { 570 } else { 550 } {
                backend = "cuda"
            } else {
                free = 0.
            }
        } else {
            free = 0.
        }
        let gpu = Gpu {
            name: dev["name"].as_str().unwrap_or_default().into(),
            amd,
            shared_total: dev["shared_total"].as_f64().is_some_and(|n| n > 0.),
            shared: shared > free,
            available: shared.max(free),
            free,
            count: 1,
            target: target.to_owned(),
        };
        if best.count == 0 || gpu.available > best.available {
            best = gpu.clone()
        }
        if !backend.is_empty() && free > GIB {
            groups.entry(backend).or_default().push(gpu)
        }
    }
    for cards in groups.values().filter(|g| g.len() > 1) {
        let combined = cards.iter().map(|g| g.free - GIB).sum::<f64>();
        if combined > best.available {
            best = cards
                .iter()
                .max_by(|a, b| a.free.total_cmp(&b.free))
                .unwrap()
                .clone();
            best.available = combined;
            best.count = cards.len();
        }
    }
    best
}

/// The graphics memory one model could use, as the chat setup plans it.
/// The picture generator sizes its offer with the same pool.
pub(super) async fn graphics_budget() -> f64 {
    let gpus = system::readings::graphics().await;
    pool(&gpus, engine::available(), Path::new("/sys")).available
}
fn gib(n: f64) -> f64 {
    (n / GIB * 10.).round() / 10.
}
fn recommendations(
    models: &[Value],
    gpu: &Gpu,
    memory: f64,
    threads: u64,
    disk: Option<f64>,
    supported: bool,
    ssd: bool,
) -> Value {
    let mut fitting = vec![];
    for m in models {
        let size = m["download_gb"].as_f64().unwrap_or(0.) * 1e9;
        let needed = (m["memory_gib"].as_f64().unwrap_or(0.) * GIB).max(size * 1.3 + 3.5 * GIB);
        let requires = m["cpu_threads"].as_u64().unwrap_or(0);
        let cpu = requires > 0 && threads >= requires && memory >= needed;
        let accelerator = memory >= 3. * GIB && gpu.available >= needed && threads >= 2;
        let download = if m["downloaded"] == true { 0. } else { size };
        if !supported || (!cpu && !accelerator) || disk.is_some_and(|bytes| bytes < download + GIB)
        {
            continue;
        }
        let mut entry = m.clone();
        entry["memory_gib"] = ((needed / GIB).ceil() as u64).into();
        entry["needs_gpu"] = (!cpu).into();
        entry["use_gpu"] = accelerator.into();
        entry["split_gpu"] = (accelerator && gpu.count > 1 && gpu.free < needed).into();
        fitting.push(entry)
    }
    fitting.sort_by_key(|v| v["use_gpu"] != true);
    let main = fitting.first();
    let size = |m: &Value| m["download_gb"].as_f64().unwrap_or_default();
    let lighter = main.and_then(|m| fitting.iter().skip(1).find(|v| size(v) < size(m)));
    let quick = main.and_then(|m| {
        let mut smaller = fitting
            .iter()
            .skip(1)
            .filter(|v| v["use_gpu"] == m["use_gpu"] && size(v) <= size(m) * 0.7);
        smaller
            .clone()
            .find(|v| size(v) <= 4.)
            .or_else(|| smaller.next())
    });
    let picture = fitting.iter().find(|v| v["vision"] == true);
    let daily = fitting.iter().find(|v| {
        gpu.shared
            && v["use_gpu"] == true
            && v["everyday_rocm_target"] == gpu.target
            && (v["ssd_offload"] != true || ssd)
    });
    let ssds = models
        .iter()
        .filter(|m| m["ssd_offload"] == true)
        .map(|m| &m["model"])
        .collect::<Vec<_>>();
    json!({"chat":main,"quick":quick,"picture":picture,"lighter":lighter,"fitting_models":fitting,"everyday":daily,"ssd_models":ssds})
}
/// The page's line about this computer. No package manager is known here.
#[cfg(windows)]
fn platform_info() -> Value {
    let total = platform::usage::memory().map(|memory| gib(memory.total as f64));
    json!({"os":"Windows","arch":env::consts::ARCH,"package_hint":"upstream","total_gib":total})
}
#[cfg(target_os = "linux")]
fn platform_info() -> Value {
    let data = fs::read_to_string("/etc/os-release").unwrap_or_default();
    let release: BTreeMap<_, _> = data
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k, v.trim_matches(['"', (39u8 as char)])))
        .collect();
    let family = ["ID", "ID_LIKE"]
        .iter()
        .filter_map(|k| release.get(k))
        .flat_map(|v| v.split_whitespace())
        .collect::<Vec<_>>();
    let hint = if family.contains(&"arch") || family.contains(&"cachyos") {
        "arch"
    } else if family.contains(&"debian") || family.contains(&"ubuntu") {
        "deb"
    } else if family.contains(&"fedora") {
        "fedora"
    } else if family.iter().any(|s| s.contains("suse")) {
        "suse"
    } else {
        "upstream"
    };
    let total = fs::read_to_string("/proc/meminfo")
        .unwrap_or_default()
        .lines()
        .find_map(|l| {
            l.strip_prefix("MemTotal:")?
                .split_whitespace()
                .next()?
                .parse::<f64>()
                .ok()
        })
        .map(|n| gib(n * 1024.));
    json!({"os":release.get("PRETTY_NAME").or_else(||release.get("NAME")).copied().unwrap_or("Linux"),"arch":env::consts::ARCH,"package_hint":hint,"total_gib":total})
}
pub(super) async fn options(s: &Session, request_refresh: bool, force: bool) -> Result {
    if request_refresh {
        refresh(s, force).await?
    }
    let root = installed::root(&s.settings().value);
    let gpus = system::readings::graphics().await;
    let mut out=api::blocking(move||{
   let state=read();let memory=engine::available();let gpu=pool(&gpus,memory,Path::new("/sys"));
   let threads=std::thread::available_parallelism().map_or(1,usize::from) as u64;
   let dir=root.ancestors().find(|d|d.is_dir()).unwrap_or(Path::new("/"));
   let space=happy_bot_platform::disk::space(dir).ok().map(|v|v.free as f64);
   let binary=starter::binary(&root,gpu.amd).is_some();
   let packages=starter::packages(gpu.amd);
   let bytes=if binary{0}else{packages.iter().map(|p|p.1).sum::<u64>()};
   let mut models=checked(&state)?.to_vec();
   for m in &mut models{m["downloaded"]=installed::downloaded(&root,m["model"].as_str().unwrap_or_default()).into();}
   let supported=binary||!packages.is_empty();
   let ssd=super::super::storage::solid_state(dir);
   let mut out=recommendations(&models,&gpu,memory,threads,space.map(|n|n-4.*bytes as f64),supported,ssd);
   out.as_object_mut().unwrap().extend(platform_info().as_object().unwrap().clone());
   let rule=&state["feature_thresholds"]["whisper_base"];
   let base=memory>=rule["ram_mib"].as_f64().unwrap_or(1024.)*1048576.&&threads>=rule["threads"].as_u64().unwrap_or(4)&&space.is_none_or(|n|n>=rule["disk_mib"].as_f64().unwrap_or(300.)*1048576.);
   let extra=json!({"ok":true,"threads":threads,"available_gib":gib(memory),"disk_free_gib":space.map(gib),
     "ollama":binary,"ollama_supported":supported,"engine_download_gb":(bytes as f64/1e8).round()/10.,
     "whisper_cli":super::super::speech::local_dictation(),"speech_model":if base{"base"}else{"tiny"},"speech_tight":memory<GIB/2.,
     "amd_engine":gpu.amd,"gpu_name":gpu.name,"gpu_count":gpu.count,"gpu_shared":gpu.shared_total,"gpu_free_gib":gib(gpu.free),"shared_budget":gpu.shared,"gpu_budget_gib":gib(gpu.available),
     "catalog_checked":state["checked_at"],"catalog_source":state["source"],"catalog_failed":state["update_failed"]==true,"catalog_due":due(&state)});
   out.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
   Ok(out)
 }).await?;
    out["local_setup"] = s.jobs.status("starter");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_enforces_real_sizes_and_unambiguous_names() {
        assert!(checked(&BUNDLED).is_ok());
        for id in ["../path:tag", "a:", "z:tag:tag", "g/xyz:z", "a:.foo"] {
            let mut doc = BUNDLED.clone();
            doc["models"][0]["model"] = id.into();
            assert!(checked(&doc).is_err())
        }
        let mut doc = BUNDLED.clone();
        doc["models"][1] = doc["models"][0].clone();
        assert!(checked(&doc).is_err());
        let mut doc = BUNDLED.clone();
        doc["models"][1]["download_gb"] = (-1).into();
        assert!(checked(&doc).is_err());
    }
    #[test]
    fn shared_memory_isnt_double_counted_and_reserves_space_for_the_desktop() {
        let sys = tempfile::tempdir().unwrap();
        fs::create_dir_all(sys.path().join("class/drm/card1/device/drm/renderD128")).unwrap();
        store::replace(
            &sys.path().join("class/kfd/kfd/topology/nodes/2/properties"),
            b"gfx_target_version 110501\nlocal_mem_size 0\ndrm_render_minor 128\nsimd_count 128\n",
        )
        .unwrap();
        let dev = json!({"driver":"amdgpu","id":"drm:card1","memory_total":4.*GIB,"memory_used":GIB,"shared_total":100.*GIB,"shared_used":GIB});
        let gpu = pool(&[dev], 64. * GIB, sys.path());
        assert_eq!(gpu.available, 60. * GIB);
        assert!(gpu.shared);
        let models = checked(&BUNDLED).unwrap();
        let fit = |disk, ssd| recommendations(models, &gpu, 64. * GIB, 32, Some(disk), true, ssd);
        assert!(fit(GIB, true)["chat"].is_null());
        assert!(fit(1e12, false)["everyday"].is_null());
        assert_eq!(
            fit(1e12, true)["everyday"]["everyday_rocm_target"],
            "110501"
        );
        assert_eq!(fit(1e12, true)["chat"]["use_gpu"], true);
    }
}
