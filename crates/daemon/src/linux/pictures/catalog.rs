//! The reviewed list of picture models and the pinned stable-diffusion.cpp
//! build that "Set it up for me" offers, ported from the reference
//! `picture_catalog.py`.
//!
//! `feeds/picture_models.json` is maintained here and is also the published
//! copy that installed builds read from the project's main branch (`FEED`), so
//! that file must keep its path. `current`
//! returns the newest good list: a copy published by the project and saved in
//! the runtime folder (`picture-catalog.json`) when its revision is not older
//! than the bundled one, else the bundled list. `refresh` fetches the published
//! copy at most once a day with a plain HTTPS GET (no redirects, 256 KiB at
//! most, 8 seconds). A failed refresh saves only its time, so a newer bundled
//! list is never hidden by an older saved copy. Unlike the reference, nothing
//! is fetched under Local Only.
//!
//! `checked` validates a document and reduces it to known fields; model ids,
//! repositories, paths, roles and digests are pattern-checked so they can be
//! used in file names, unit arguments and download URLs. `size_of` names the
//! computer's size from its graphics memory and `offered` orders the models
//! for one size. `current` reads one small runtime file and `refresh` may
//! fetch; everything else is pure.
use super::super::{network, platform, store};
use regex::Regex;
use serde_json::{Value, json};
use std::{sync::LazyLock, time::Duration};

const FEED: &str =
    "https://raw.githubusercontent.com/Dragonswithin/happy-bot-rust/main/feeds/picture_models.json";
const DAY: f64 = 86400.;
const MAX_BYTES: usize = 256 * 1024;
pub(super) const SIZES: [&str; 4] = ["cpu", "small", "middle", "large"];
const ROLES: [&str; 8] = [
    "diffusion-model",
    "model",
    "llm",
    "vae",
    "clip_l",
    "t5xxl",
    "clip_g",
    "llm_vision",
];
static BUNDLED: LazyLock<Value> = LazyLock::new(|| {
    checked(
        &serde_json::from_str(include_str!("../../../../../feeds/picture_models.json"))
            .expect("bundled JSON"),
    )
    .expect("bundled picture model list")
});
static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("static pattern")
}
static ID: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[a-z0-9][a-z0-9.-]{0,63}$"));
static REPO: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,95}/[A-Za-z0-9][A-Za-z0-9._-]{0,95}$"));
static PATH: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Za-z0-9][A-Za-z0-9._/-]{0,255}$"));
static SHA: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[0-9a-f]{64}$"));
static ASSET: LazyLock<Regex> = LazyLock::new(|| pattern(r"^sd-[A-Za-z0-9._-]{1,200}\.zip$"));
static RELEASE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$"));

type Check<T> = std::result::Result<T, &'static str>;
fn text(v: &Value, limit: usize) -> bool {
    v.as_str()
        .is_some_and(|s| !s.is_empty() && s.chars().count() <= limit)
}
fn matches(re: &Regex, v: &Value) -> bool {
    v.as_str().is_some_and(|s| re.is_match(s))
}
fn int(v: &Value, low: u64, high: u64) -> bool {
    v.as_u64().is_some_and(|n| (low..high).contains(&n))
}
fn build(v: &Value) -> Check<Value> {
    if !(matches(&ASSET, &v["file"])
        && int(&v["bytes"], 1, 2 * 1024 * 1024 * 1024)
        && matches(&SHA, &v["sha256"]))
    {
        return Err("Invalid generator build");
    }
    Ok(json!({"file":v["file"],"bytes":v["bytes"],"sha256":v["sha256"]}))
}
fn file(v: &Value) -> Check<Value> {
    let role = v["role"].as_str().unwrap_or_default();
    if !(ROLES.contains(&role)
        && matches(&REPO, &v["repo"])
        && matches(&PATH, &v["path"])
        && !v["path"]
            .as_str()
            .unwrap_or("..")
            .split('/')
            .any(|p| p == "..")
        && int(&v["bytes"], 1, 64 * 1024 * 1024 * 1024)
        && matches(&SHA, &v["sha256"]))
    {
        return Err("Invalid model file");
    }
    Ok(
        json!({"role":role,"repo":v["repo"],"path":v["path"],"bytes":v["bytes"],"sha256":v["sha256"]}),
    )
}
fn sizes(v: &Value) -> Option<Vec<&str>> {
    v.as_array()?
        .iter()
        .map(|s| s.as_str().filter(|s| SIZES.contains(s)))
        .collect()
}
/// One model entry, validated and reduced to the reference's known fields.
fn model_entry(v: &Value) -> Check<Value> {
    if !matches(&ID, &v["id"]) {
        return Err("Invalid model id");
    }
    if !["title", "maker", "about"].iter().all(|k| text(&v[k], 400)) {
        return Err("Invalid model description");
    }
    let l = &v["licence"];
    if !(text(&l["name"], 80)
        && l["free"].is_boolean()
        && text(&l["terms"], 400)
        && l["url"].as_str().is_some_and(|u| u.starts_with("https://")))
    {
        return Err("Invalid model licence");
    }
    let (Some(offered), Some(recommended)) = (sizes(&v["sizes"]), sizes(&v["recommended"])) else {
        return Err("Invalid model sizes");
    };
    if offered.is_empty() || !recommended.iter().all(|s| offered.contains(s)) {
        return Err("Invalid model sizes");
    }
    if !recommended.is_empty() && l["free"] != true {
        return Err("Only a free-licence model may be recommended");
    }
    let number =
        |k: &str, low: f64, high: f64| v[k].as_f64().is_some_and(|n| n >= low && n <= high);
    if !(["edits", "offload", "vae_tiling"]
        .iter()
        .all(|k| v[k].is_boolean())
        && v["steps"].as_u64().is_some_and(|n| (1..=100).contains(&n))
        && number("cfg", 0., 30.)
        && v["picture"]
            .as_u64()
            .is_some_and(|n| (256..=2048).contains(&n))
        && number("memory_gib", f64::MIN_POSITIVE, 256.)
        && v.get("no_text_hint").is_none_or(Value::is_boolean))
    {
        return Err("Invalid model settings");
    }
    let files = v["files"]
        .as_array()
        .filter(|f| (1..=8).contains(&f.len()))
        .ok_or("Invalid model files")?
        .iter()
        .map(file)
        .collect::<Check<Vec<_>>>()?;
    let mut roles: Vec<_> = files.iter().map(|f| f["role"].to_string()).collect();
    roles.sort();
    roles.dedup();
    if roles.len() != files.len() {
        return Err("A model file role is repeated");
    }
    let mut entry = json!({"no_text_hint":v.get("no_text_hint").cloned().unwrap_or(json!(true)),
        "cfg":v["cfg"].as_f64().unwrap_or_default(),
        "licence":{"name":l["name"],"free":l["free"],"terms":l["terms"],"url":l["url"]},
        "sizes":offered,"recommended":recommended,"files":files});
    for k in [
        "id",
        "title",
        "maker",
        "about",
        "edits",
        "offload",
        "vae_tiling",
        "steps",
        "picture",
        "memory_gib",
    ] {
        entry[k] = v[k].clone();
    }
    Ok(entry)
}
/// A whole list, validated; exactly one model is recommended for each size.
pub(super) fn checked(doc: &Value) -> Check<Value> {
    if doc["schema"] != 1 {
        return Err("Unsupported picture model list");
    }
    let revision = doc["revision"]
        .as_u64()
        .filter(|n| *n >= 1)
        .ok_or("Invalid revision")?;
    let server = &doc["server"];
    let builds = server["builds"].as_object();
    if !(matches(&RELEASE, &server["release"])
        && builds
            .is_some_and(|b| b.len() == 2 && b.contains_key("vulkan") && b.contains_key("cpu")))
    {
        return Err("Invalid generator");
    }
    let models = doc["models"]
        .as_array()
        .filter(|m| (1..=64).contains(&m.len()))
        .ok_or("Invalid model list")?
        .iter()
        .map(model_entry)
        .collect::<Check<Vec<_>>>()?;
    let mut ids: Vec<_> = models.iter().map(|m| m["id"].to_string()).collect();
    ids.sort();
    ids.dedup();
    if ids.len() != models.len() {
        return Err("A model id is repeated");
    }
    for size in SIZES {
        let count = models
            .iter()
            .filter(|m| {
                m["recommended"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| s == size)
            })
            .count();
        if count != 1 {
            return Err("Exactly one model must be recommended for each computer size");
        }
    }
    Ok(json!({"schema":1,"revision":revision,
        "reviewed_on":doc["reviewed_on"].as_str().unwrap_or_default(),
        "server":{"release":server["release"],"builds":{"vulkan":build(&server["builds"]["vulkan"])?,"cpu":build(&server["builds"]["cpu"])?}},
        "models":models}))
}

fn saved_path() -> std::path::PathBuf {
    platform::runtime_root().join("picture-catalog.json")
}
/// The list in use, with `checked_at` and `source` ("project" or "bundled").
pub(super) fn current() -> Value {
    let state = store::json(&saved_path(), Value::Null).unwrap_or_default();
    let checked_at = state["checked_at"].as_u64().unwrap_or(0);
    if state["source"] == "project"
        && let Ok(mut doc) = checked(&state)
        && doc["revision"].as_u64() >= BUNDLED["revision"].as_u64()
    {
        doc["checked_at"] = checked_at.into();
        doc["source"] = "project".into();
        return doc;
    }
    let mut doc = BUNDLED.clone();
    doc["checked_at"] = checked_at.into();
    doc["source"] = "bundled".into();
    doc
}
async fn fetch() -> Option<Value> {
    let url = network::endpoint(FEED).ok()?;
    let reply = network::client(&url, Duration::from_secs(8))
        .ok()?
        .get(url)
        .header("Accept", "application/json")
        .send()
        .await
        .ok()?;
    let bytes = network::read(reply, MAX_BYTES).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}
/// Refresh the published list when the last check is a day old. Skipped under
/// Local Only; a failure keeps the current list.
pub(super) async fn refresh(local_only: bool) -> Value {
    let state = current();
    let due = |s: &Value| store::now() - s["checked_at"].as_f64().unwrap_or(0.) >= DAY;
    if local_only || !due(&state) {
        return state;
    }
    let _guard = REFRESH.lock().await;
    let mut state = current();
    if !due(&state) {
        return state;
    }
    let now = store::now() as u64;
    let found = fetch()
        .await
        .and_then(|doc| checked(&doc).ok())
        .filter(|doc| doc["revision"].as_u64() >= state["revision"].as_u64());
    let kept = if let Some(mut doc) = found {
        doc["source"] = "project".into();
        doc["checked_at"] = now.into();
        state = doc.clone();
        doc
    } else {
        state["checked_at"] = now.into();
        state["update_failed"] = "The published list could not be read.".into();
        json!({"source":"bundled","checked_at":now,"update_failed":state["update_failed"]})
    };
    let _ = store::save(&saved_path(), &kept);
    state
}
/// The computer's size for pictures from its graphics memory in bytes.
pub(super) fn size_of(gpu_bytes: f64, vulkan: bool) -> &'static str {
    let gib = if vulkan { gpu_bytes / 1073741824. } else { 0. };
    [("large", 20.), ("middle", 8.), ("small", 4.)]
        .into_iter()
        .find(|(_, from)| gib >= *from)
        .map_or("cpu", |(size, _)| size)
}
fn index(size: &str) -> usize {
    SIZES.iter().position(|s| *s == size).unwrap_or(0)
}
fn listed(m: &Value, key: &str, size: &str) -> bool {
    m[key]
        .as_array()
        .is_some_and(|a| a.iter().any(|s| s == size))
}
/// The models for a computer of `size` and smaller sizes: its suggestion
/// first, then free licences, then those made for larger computers.
pub(super) fn offered(doc: &Value, size: &str) -> Vec<Value> {
    let reach: &[&str] = if size == "cpu" {
        &["cpu"]
    } else {
        &SIZES[..=index(size)]
    };
    let mut found: Vec<Value> = doc["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| reach.iter().any(|s| listed(m, "sizes", s)))
        .cloned()
        .collect();
    found.sort_by_key(|m| {
        let largest = reach
            .iter()
            .filter(|s| listed(m, "sizes", s))
            .map(|s| index(s))
            .max()
            .unwrap_or(0);
        (
            !listed(m, "recommended", size),
            m["licence"]["free"] != true,
            std::cmp::Reverse(largest),
        )
    });
    found
}
/// Whether an `installed.json` record's model is a valid list entry.
pub(super) fn valid_entry(v: &Value) -> bool {
    model_entry(v).is_ok()
}
/// Whether `v` is safe to use as a release in a folder name.
pub(super) fn valid_release(v: &str) -> bool {
    RELEASE.is_match(v)
}
/// The list's entry for `id`, if any.
pub(super) fn model<'a>(doc: &'a Value, id: &str) -> Option<&'a Value> {
    doc["models"]
        .as_array()?
        .iter()
        .find(|m| !id.is_empty() && m["id"] == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_list_validates_and_orders_by_size() {
        let doc = BUNDLED.clone();
        assert_eq!(size_of(16. * 1073741824., true), "middle");
        assert_eq!(size_of(32. * 1073741824., false), "cpu");
        assert_eq!(size_of(4. * 1073741824., true), "small");
        let cpu = offered(&doc, "cpu");
        assert_eq!(cpu[0]["id"], "sdxs-512");
        assert!(cpu.iter().all(|m| listed(m, "sizes", "cpu")));
        let middle = offered(&doc, "middle");
        assert_eq!(middle[0]["id"], "flux2-klein-4b");
        assert!(middle.iter().any(|m| m["id"] == "sdxs-512"));
        assert!(model(&doc, "ernie-image-turbo").unwrap()["no_text_hint"] == false);
        assert!(model(&doc, "").is_none());
    }
    #[test]
    fn unsafe_entries_are_refused() {
        let doc = BUNDLED.clone();
        let mut bad = doc["models"][0].clone();
        bad["files"][0]["path"] = "../escape".into();
        assert!(model_entry(&bad).is_err());
        let mut bad = doc["models"][0].clone();
        bad["files"][0]["repo"] = "no-slash".into();
        assert!(model_entry(&bad).is_err());
        let mut bad = doc.clone();
        bad["models"][1]["recommended"] = json!(["small", "cpu"]);
        bad["models"][1]["sizes"] = json!(["small", "cpu"]);
        assert!(checked(&bad).is_err(), "two suggestions for cpu");
        let mut bad = doc.clone();
        bad["server"]["builds"]["cpu"]["file"] = "evil.sh".into();
        assert!(checked(&bad).is_err());
    }
}
