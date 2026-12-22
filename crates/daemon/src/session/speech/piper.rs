//! Piper voices for Read aloud: the catalog, the user's language's best voice,
//! verified voice downloads and the one-step setup, ported from the reference
//! `read_aloud.py`.
//!
//! The catalog (`voices.json`) and voice files come from the Piper project on
//! Hugging Face (`REPOSITORY`) and each voice's official sample from the Piper
//! samples site (`SAMPLES`). Voices are stored as `<voices>/<key>/<key>.onnx`
//! with its `.onnx.json` beside it; `<voices>` is the relocatable `voices`
//! feature store under the data root, the reference's exact layout. A voice is
//! staged in a private temporary directory, each file checked against the
//! catalog's MD5, then renamed into place, so a partial voice never appears.
//! The engine itself is the `piper` program from `PATH` or the private
//! `piper-tts==1.8.0` environment (`packages`).
//!
//! All functions block on the network or on `piper`; callers run them on a
//! blocking thread and refuse them first while Local Only is on. Errors are
//! `Fault`s whose messages the routes show as they are.
//!
//! `HAPPY_BOT_PIPER_MIRROR` may name a loopback `http://` origin that serves
//! `/voices/...` and `/samples/...` in place of both sites. Any other value is
//! ignored. It exists so process tests exercise the real download, digest and
//! setup paths without contacting the internet.
use super::{super::packages, md5::Md5};
use crate::session::{
    api::{Fault, Result},
    platform, store,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

const REPOSITORY: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main";
const SAMPLES: &str = "https://rhasspy.github.io/piper-samples/samples";
pub(super) const MAX_SAMPLE_BYTES: u64 = 4 * 1024 * 1024;
pub(super) const PACKAGE: &str = "piper-tts==1.8.0";
const FALLBACK_LOCALE: &str = "en_US";
const SETUP_TEXT: &str = "Hello. This is your Happy Bot reading voice.";

fn mirror() -> Option<String> {
    std::env::var("HAPPY_BOT_PIPER_MIRROR")
        .ok()
        .filter(|m| m.starts_with("http://") && happy_bot_core::loopback(m))
        .map(|m| m.trim_end_matches('/').to_owned())
}
fn repository() -> String {
    mirror().map_or_else(|| REPOSITORY.into(), |m| m + "/voices")
}
fn samples() -> String {
    mirror().map_or_else(|| SAMPLES.into(), |m| m + "/samples")
}
fn agent(seconds: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .https_only(mirror().is_none())
        .max_redirects(6)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into()
}
fn unreachable(what: &str) -> Fault {
    Fault::new(
        "unreachable",
        format!("{what} could not be reached. Check the internet connection and try again."),
    )
}
/// A public download of at most `limit` bytes, read into `out`; returns the size.
pub(super) fn fetch(url: &str, seconds: u64, limit: u64, out: &mut dyn Write) -> Result<u64> {
    let host = url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_default();
    let mut reply = agent(seconds)
        .get(url)
        .call()
        .map_err(|_| unreachable(&host))?;
    if !reply.status().is_success() {
        return Err(Fault::new(
            "unreachable",
            format!(
                "{host} refused the request (HTTP {}).",
                reply.status().as_u16()
            ),
        ));
    }
    let mut body = reply.body_mut().with_config().limit(limit + 1).reader();
    let mut chunk = vec![0; 128 * 1024];
    let mut total = 0;
    loop {
        let n = body.read(&mut chunk).map_err(|_| unreachable(&host))?;
        if n == 0 {
            return Ok(total);
        }
        total += n as u64;
        if total > limit {
            return Err(Fault::failed("The download was larger than expected."));
        }
        out.write_all(&chunk[..n]).map_err(|_| store::storage())?;
    }
}

pub(super) fn voice_folder() -> PathBuf {
    platform::data_root().join("voices")
}
pub(super) fn installed_voices() -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(voice_folder())
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|dir| fs::read_dir(dir.path()).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "onnx")
                && p.is_file()
                && PathBuf::from(format!("{}.json", p.display())).is_file()
        })
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}
pub(super) fn catalog() -> Result<Value> {
    let mut bytes = Vec::new();
    fetch(
        &format!("{}/voices.json", repository()),
        15,
        32 * 1024 * 1024,
        &mut bytes,
    )?;
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| Fault::failed("The voice list was not what was expected."))
}
fn language_of(locale: &str) -> String {
    locale
        .split('.')
        .next()
        .unwrap_or_default()
        .replace('-', "_")
        .to_lowercase()
}
fn files(spec: &Value) -> impl Iterator<Item = (&String, &Value)> {
    spec["files"].as_object().into_iter().flatten()
}
/// `{"voices", "recommended", "bytes"}`: the catalog's keys, the best voice for
/// `locale` (same region, then medium quality, then the smallest), and each
/// voice's download size.
pub(super) fn voice_choices(locale: &str, catalog: &Value) -> Value {
    let language = language_of(locale);
    let family = language.split('_').next().unwrap_or_default().to_owned();
    let mut matches = Vec::new();
    let mut sizes = BTreeMap::new();
    let entries = catalog.as_object().into_iter().flatten();
    for (name, spec) in entries {
        let code = spec["language"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase();
        let size: u64 = files(spec)
            .filter(|(path, _)| path.ends_with(".onnx") || path.ends_with(".onnx.json"))
            .map(|(_, info)| info["size_bytes"].as_u64().unwrap_or(0))
            .sum();
        sizes.insert(name.clone(), size);
        if !code.is_empty() && code.split('_').next() == Some(family.as_str()) {
            matches.push((
                code != language,
                spec["quality"] != "medium",
                size,
                name.clone(),
            ));
        }
    }
    let recommended = matches.into_iter().min().map(|m| m.3).unwrap_or_default();
    let voices: Vec<&String> = sizes.keys().collect();
    json!({"voices":voices,"recommended":recommended,"bytes":sizes})
}
/// The Piper voices as the Read aloud page lists them, by language.
pub(super) fn voice_catalog(locale: &str, catalog: &Value) -> Value {
    let choices = voice_choices(locale, catalog);
    let downloaded: Vec<String> = installed_voices()
        .iter()
        .filter_map(|p| Path::new(p).file_stem()?.to_str().map(str::to_owned))
        .collect();
    let mut languages: BTreeMap<String, String> = BTreeMap::new();
    let mut voices = Vec::new();
    for (key, spec) in catalog.as_object().into_iter().flatten() {
        let language = &spec["language"];
        let family = language["family"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map_or_else(
                || key.split('_').next().unwrap_or_default().to_owned(),
                str::to_owned,
            );
        let name = languages
            .entry(family.clone())
            .or_insert_with(|| {
                language["name_english"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&family)
                    .to_owned()
            })
            .clone();
        let mut speakers: Vec<(&String, i64)> = spec["speaker_id_map"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(n, id)| (n, id.as_i64().unwrap_or(0)))
            .collect();
        speakers.sort_by_key(|(_, id)| *id);
        voices.push(json!({
            "key":key,
            "name":spec["name"].as_str().filter(|s|!s.is_empty()).unwrap_or(key),
            "family":family,
            "language":name,
            "country":language["country_english"].as_str().unwrap_or_default(),
            "quality":spec["quality"].as_str().unwrap_or_default(),
            "speakers":spec["num_speakers"].as_i64().filter(|n|*n>0).unwrap_or(1),
            "speaker_names":speakers.iter().map(|(n,_)|n).collect::<Vec<_>>(),
            "bytes":choices["bytes"][key].as_u64().unwrap_or(0),
            "downloaded":downloaded.contains(key),
        }));
    }
    let wanted = language_of(locale)
        .split('_')
        .next()
        .unwrap_or_default()
        .to_owned();
    let mut listed: Vec<(&String, &String)> = languages.iter().collect();
    listed.sort_by_key(|(_, name)| (*name).clone());
    json!({
        "voices":voices,
        "recommended":choices["recommended"],
        "languages":listed.iter().map(|(f,n)|json!({"family":f,"name":n})).collect::<Vec<_>>(),
        "language":if languages.contains_key(&wanted){wanted}else{"en".into()},
    })
}
fn valid_name(name: &Value) -> Result<&str> {
    name.as_str()
        .filter(|n| {
            !n.is_empty()
                && n.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
        .ok_or_else(|| Fault::invalid("Choose a voice from the Piper catalog."))
}
fn listed<'a>(catalog: &'a Value, name: &str) -> Result<&'a Value> {
    catalog
        .get(name)
        .filter(|s| s.is_object())
        .ok_or_else(|| Fault::invalid("This voice is no longer listed."))
}
/// The address of one speaker's official sample of a catalog voice.
pub(super) fn sample_url(catalog: &Value, name: &Value, speaker: &Value) -> Result<String> {
    let name = valid_name(name)?;
    let spec = listed(catalog, name)?;
    let count = spec["num_speakers"].as_i64().unwrap_or(1).max(1);
    let speaker = speaker
        .as_i64()
        .filter(|s| speaker.is_i64() && (0..count).contains(s))
        .ok_or_else(|| Fault::invalid("Choose one of this voice's speakers."))?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let language = &spec["language"];
    Ok(format!(
        "{}/{}/{}/{}/{}/speaker_{speaker}.mp3",
        samples(),
        text(&language["family"]),
        text(&language["code"]),
        text(&spec["name"]),
        text(&spec["quality"])
    ))
}
/// Download one catalog voice (and Piper, when missing); its `.onnx` path.
pub(super) fn download_voice(catalog: &Value, name: &Value, local_only: bool) -> Result<String> {
    let name = valid_name(name)?;
    let spec = listed(catalog, name)?;
    packages::executable(PACKAGE, "piper", true, local_only)?;
    let folder = voice_folder();
    store::mkdir(&folder).map_err(|_| store::storage())?;
    let model = folder.join(name).join(format!("{name}.onnx"));
    let config = PathBuf::from(format!("{}.json", model.display()));
    if model.is_file() && config.is_file() {
        return Ok(model.to_string_lossy().into_owned());
    }
    let staging = tempfile::tempdir_in(&folder).map_err(|_| store::storage())?;
    let staged = staging.path().join(name);
    store::mkdir(&staged).map_err(|_| store::storage())?;
    for suffix in [".onnx", ".onnx.json"] {
        let filename = format!("{name}{suffix}");
        let (remote, info) = files(spec)
            .find(|(path, _)| Path::new(path).file_name().is_some_and(|f| *f == *filename))
            .ok_or_else(|| Fault::invalid("The voice catalog has an incomplete file list."))?;
        let limit = info["size_bytes"].as_u64().unwrap_or(0).max(1024) + 1024 * 1024;
        let mut file = fs::File::create(staged.join(&filename)).map_err(|_| store::storage())?;
        let mut digest = Digesting(Md5::new(), &mut file);
        fetch(
            &format!("{}/{remote}", repository()),
            60 * 60,
            limit,
            &mut digest,
        )?;
        if Some(digest.0.hex().as_str()) != info["md5_digest"].as_str() {
            return Err(Fault::failed(
                "The downloaded voice is incomplete. Try the download again.",
            ));
        }
    }
    let target = model.parent().ok_or_else(store::storage)?;
    if fs::rename(&staged, target).is_err() && !(model.is_file() && config.is_file()) {
        return Err(store::storage());
    }
    Ok(model.to_string_lossy().into_owned())
}
struct Digesting<'a>(Md5, &'a mut fs::File);
impl Write for Digesting<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.update(data);
        self.1.write_all(data)?;
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.1.flush()
    }
}
pub(super) fn audio_player() -> Option<PathBuf> {
    ["pw-play", "paplay", "aplay"]
        .into_iter()
        .find_map(platform::files::program)
}
/// Install Piper and the best voice for `locale`, and prove it speaks:
/// `{"path", "voice"}`.
pub(super) fn set_up_voice(locale: &str, local_only: bool) -> Result<Value> {
    if audio_player().is_none() {
        return Err(Fault::failed(
            "Install PipeWire, PulseAudio or ALSA's audio tools (pw-play, paplay or aplay) so Happy Bot can play its voice.",
        ));
    }
    let engine = packages::executable(PACKAGE, "piper", true, local_only)?.ok_or_else(|| {
        Fault::failed(
            "The Piper speech engine could not be installed. Check free space and the internet connection, then try again.",
        )
    })?;
    let catalog = catalog()?;
    let pick = |l: &str| {
        voice_choices(l, &catalog)["recommended"]
            .as_str()
            .map(str::to_owned)
    };
    let voice = pick(locale)
        .filter(|v| !v.is_empty())
        .or_else(|| pick(FALLBACK_LOCALE))
        .filter(|v| !v.is_empty())
        .ok_or_else(|| {
            Fault::failed("The Piper voice catalog lists no voice to use. Try again later.")
        })?;
    let model = download_voice(&catalog, &json!(voice), local_only)?;
    let runtime = platform::runtime_root();
    let directory = tempfile::tempdir_in(&runtime).map_err(|_| store::storage())?;
    let sample = directory.path().join("test.wav");
    let silent = || {
        Fault::failed(
            "The voice was downloaded but could not speak. Try again, or choose another voice.",
        )
    };
    let mut child = std::process::Command::new(&engine)
        .args(["--model", &model, "--output_file"])
        .arg(&sample)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| silent())?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(SETUP_TEXT.as_bytes());
    }
    let stop = std::sync::atomic::AtomicBool::new(false);
    if !super::reader::wait(&mut child, &stop, Duration::from_secs(120)).is_ok_and(|ok| ok) {
        return Err(silent());
    }
    let audio = fs::read(&sample).unwrap_or_default();
    if audio.len() < 4096 || &audio[..4] != b"RIFF" || &audio[8..12] != b"WAVE" {
        return Err(Fault::failed(
            "The voice was downloaded but made no sound. Try again, or choose another voice.",
        ));
    }
    Ok(json!({"path":model,"voice":voice}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(code: &str, quality: &str) -> Value {
        json!({"language":{"code":code},"quality":quality,"files":{
            "voice.onnx":{"size_bytes":100},"voice.onnx.json":{"size_bytes":2},"MODEL_CARD":{"size_bytes":3}}})
    }
    #[test]
    fn suggestions_match_region_quality_and_size() {
        let voices = json!({"regional":entry("en_US","low"),"medium":entry("en_US","medium"),
            "british":entry("en_GB","medium"),"french":entry("fr_FR","medium")});
        let result = voice_choices("en-US.UTF-8", &voices);
        assert_eq!(result["recommended"], "medium");
        assert_eq!(result["bytes"]["medium"], 102);
        assert_eq!(voice_choices("fr_CA", &voices)["recommended"], "french");
        assert_eq!(voice_choices("it_IT", &voices)["recommended"], "");
    }
    fn listed_entry(code: &str, name: &str, quality: &str, speakers: i64) -> Value {
        let (family, region) = code.split_once('_').unwrap();
        let map: serde_json::Map<String, Value> = if speakers > 1 {
            (0..speakers)
                .map(|i| (format!("p{}", 225 + i), json!(i)))
                .collect()
        } else {
            Default::default()
        };
        json!({"name":name,"quality":quality,"num_speakers":speakers,"speaker_id_map":map,
            "language":{"code":code,"family":family,
                "name_english":if family=="en"{"English"}else{"German"},
                "country_english":match region{"US"=>"United States","GB"=>"United Kingdom",_=>"Germany"}},
            "files":{format!("{code}-{name}-{quality}.onnx"):{"size_bytes":63_000_000},"x.onnx.json":{"size_bytes":5}}})
    }
    #[test]
    fn catalog_lists_by_language_and_samples_are_checked() {
        let catalog = json!({"en_US-lessac-medium":listed_entry("en_US","lessac","medium",1),
            "en_GB-vctk-medium":listed_entry("en_GB","vctk","medium",109),
            "de_DE-thorsten-high":listed_entry("de_DE","thorsten","high",1)});
        let listed = voice_catalog("en_US.UTF-8", &catalog);
        assert_eq!(listed["language"], "en");
        assert_eq!(listed["recommended"], "en_US-lessac-medium");
        assert_eq!(
            listed["languages"],
            json!([{"family":"en","name":"English"},{"family":"de","name":"German"}])
        );
        let vctk = listed["voices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["key"] == "en_GB-vctk-medium")
            .unwrap();
        assert_eq!(vctk["country"], "United Kingdom");
        assert_eq!(vctk["speakers"], 109);
        assert_eq!(vctk["bytes"], 63_000_005);
        assert_eq!(vctk["speaker_names"][0], "p225");
        assert_eq!(vctk["speaker_names"][1], "p226");
        assert_eq!(
            sample_url(&catalog, &json!("en_GB-vctk-medium"), &json!(5)).unwrap(),
            format!("{SAMPLES}/en/en_GB/vctk/medium/speaker_5.mp3")
        );
        for bad in [json!(109), json!(-1), json!("2"), json!(1.0)] {
            assert!(sample_url(&catalog, &json!("en_GB-vctk-medium"), &bad).is_err());
        }
        assert_eq!(voice_catalog("xx_YY", &catalog)["language"], "en");
        assert!(sample_url(&catalog, &json!("../etc"), &json!(0)).is_err());
        assert!(sample_url(&catalog, &json!("en_US-missing-medium"), &json!(0)).is_err());
    }
}
